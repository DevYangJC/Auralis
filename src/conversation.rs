//! One long conversation with the model, over a WebSocket that stays open. Nothing of it is stored at OpenAI (`store: false`):
//! an answer can be gone on from only as long as this connection lives. Several questions can be under way at a time, each on a lane of
//! its own; the newest answer of a lane is the one that can be gone on from.
//!
//! DeepSeek has nothing like that: it remembers nothing, and there is no connection to keep. There every question is a request of its own
//! that brings along everything said before it, which is kept here. For everybody else this looks like a connection that never breaks.
use crate::auth::Auth;
use crate::log::Log;
use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use reqwest::header::AUTHORIZATION;
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

/// OpenAI answers at most sixteen questions at a time on one connection.
const LANES: usize = 16;
/// OpenAI closes a connection after an hour. A new one is opened a little earlier, when nothing is under way.
const OLD: Duration = Duration::from_secs(55 * 60);
/// After a connection could not be made, the next try comes no sooner than this.
const AGAIN: Duration = Duration::from_secs(5);
const PING: Duration = Duration::from_secs(15);
const NO_LIFE: Duration = Duration::from_secs(40);
/// So many answers can still be gone on from, where all that was said is kept here.
const KEPT: usize = 16;
/// How many recent screenshots a stateless provider keeps verbatim. Older ones become short text notes: this keeps the reasoning, tool
/// results and observations without letting every screenshot be uploaded again on every turn.
const KEPT_SCREENS: usize = 4;
/// The marker left where an old screenshot deliberately left the context.
pub const OMITTED_SCREEN: &str =
    "An earlier screenshot was omitted from the conversation to keep it within context. Use your earlier written observations, tool results, notes, and the remaining recent screenshots.";

/// A part of a message with this field goes along once, and is not told again with the rest of the conversation. Nobody else knows the field.
pub const ONCE: &str = "once";

/// The message as the service is to get it.
pub fn as_sent(message: &mut Value) {
    // Function results have no content field. Inserting content: null makes a strict service reject them.
    for part in message.get_mut("content").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        part.remove(ONCE);
    }
}

/// The message as it is told again later.
fn as_kept(message: &mut Value) {
    if let Some(parts) = message.get_mut("content").and_then(Value::as_array_mut) {
        parts.retain(|p| p.get(ONCE).is_none());
    }
}

fn screens_in(items: &[Arc<str>]) -> usize {
    items
        .iter()
        .filter(|item| item.contains("input_image"))
        .filter_map(|item| serde_json::from_str::<Value>(item).ok())
        .map(|item| {
            item["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|part| part["type"] == "input_image")
                .count()
        })
        .sum()
}

/// Replace all but the newest `keep` screenshots with a short note. Parsing individual history items keeps every call, result, thought
/// and observation byte-for-byte intact; an unreadable item is left as it was. Returns how many pictures were omitted.
fn forget_old_screens(items: &mut [Arc<str>], keep: usize) -> usize {
    let mut left = keep;
    let mut omitted = 0;
    for item in items.iter_mut().rev() {
        if !item.contains("input_image") {
            continue;
        }
        let Ok(mut value) = serde_json::from_str::<Value>(item) else { continue };
        let Some(content) = value.get_mut("content").and_then(Value::as_array_mut) else { continue };
        let mut changed = false;
        for part in content.iter_mut().rev().filter(|part| part["type"] == "input_image") {
            if left > 0 {
                left -= 1;
            } else {
                *part = json!({"type": "input_text", "text": OMITTED_SCREEN});
                omitted += 1;
                changed = true;
            }
        }
        if changed {
            *item = Arc::from(value.to_string());
        }
    }
    omitted
}

#[derive(Default)]
struct State {
    /// Counts the connections: what was said on an earlier one is gone.
    number: u64,
    out: Option<mpsc::UnboundedSender<String>>,
    born: Option<Instant>,
    opening: bool,
    failed: Option<Instant>,
    /// Questions whose answers are not complete yet.
    lanes: HashMap<String, mpsc::UnboundedSender<Value>>,
    /// The lane to try first: each in turn, so that what was said last on one of them stays there for a while.
    turn: usize,
    /// What was said up to each of the last answers and with it, where the other side does not remember it: every piece as it is sent.
    /// Conversations that share a beginning share the pieces, for the pictures in them are large.
    told: VecDeque<(String, Vec<Arc<str>>)>,
    /// A clean local copy of each WebSocket request while its answer is arriving.
    pending: HashMap<String, (Vec<Arc<str>>, bool)>,
    /// These server-side response chains contain one-shot pictures and must not be continued.
    once_answers: HashSet<String>,
}

#[derive(Clone)]
pub struct Line {
    url: String,
    auth: Auth,
    log: Log,
    /// Set for a service that remembers nothing.
    http: Option<reqwest::Client>,
    state: Arc<Mutex<State>>,
}

/// The answer to one question, piece by piece.
pub struct Answer {
    pub lane: String,
    pub events: mpsc::UnboundedReceiver<Value>,
    /// Closes a stateless HTTP request as soon as nobody wants its answer, instead of waiting for the next SSE chunk.
    cancel: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for Answer {
    fn drop(&mut self) {
        if let Some(task) = &self.cancel {
            task.abort();
        }
    }
}

/// Nothing more comes on this lane after that.
fn last(kind: &str) -> bool {
    matches!(kind, "response.completed" | "response.incomplete" | "response.failed" | "error")
}

impl Line {
    /// `url`: the address for ordinary requests.
    pub fn new(url: &str, auth: Auth, log: Log) -> Self {
        Self { url: url.replacen("http", "ws", 1), auth, log, http: None, state: Arc::default() }
    }

    /// For a service that remembers nothing.
    pub fn telling_all(url: &str, auth: Auth, log: Log, http: reqwest::Client) -> Self {
        Self { url: url.into(), auth, log, http: Some(http), state: Arc::default() }
    }

    /// The number of the connection, if there is one that can be used now.
    pub fn number(&self) -> Option<u64> {
        let mut s = self.state.lock().unwrap();
        if self.http.is_some() {
            return Some(s.number);
        }
        if s.lanes.is_empty() && s.born.is_some_and(|b| b.elapsed() > OLD) {
            (s.out, s.born) = (None, None);
            s.told.clear();
            s.once_answers.clear();
        }
        s.out.as_ref().map(|_| s.number)
    }

    /// Connect in the background, unless that is done or being done.
    pub fn open(&self) {
        if self.http.is_some() {
            return;
        }
        {
            let mut s = self.state.lock().unwrap();
            if s.out.is_some() || s.opening || s.failed.is_some_and(|t| t.elapsed() < AGAIN) {
                return;
            }
            s.opening = true;
        }
        let me = self.clone();
        tokio::spawn(async move {
            let t0 = Instant::now();
            if let Err(e) = me.serve(t0).await {
                me.log.ev("line_down", json!({"error": me.auth.redact(&format!("{e:#}")), "after_s": t0.elapsed().as_secs()}));
            }
        });
    }

    async fn serve(&self, t0: Instant) -> Result<()> {
        let connect = async {
            let (mut req, auth) = (self.url.as_str().into_client_request()?, self.auth.header().await?);
            req.headers_mut().insert(AUTHORIZATION, auth.clone());
            let c = tokio::time::timeout(Duration::from_secs(10), crate::proxy::connect(req)).await.context("连接超时")?;
            if let (Err(tungstenite::Error::Http(r)), Some(p)) = (&c, self.auth.plan())
                && r.status() == 401
            {
                p.renew_refused(&auth).await?;
            }
            anyhow::Ok(c?.0)
        };
        let ws = connect.await;
        let (out, mut to_send) = mpsc::unbounded_channel::<String>();
        let number = {
            let mut s = self.state.lock().unwrap();
            s.opening = false;
            if ws.is_err() {
                s.failed = Some(Instant::now());
            } else {
                s.number += 1;
                (s.out, s.born, s.failed) = (Some(out), Some(Instant::now()), None);
                s.lanes.clear();
                s.pending.clear();
                s.told.clear();
                s.once_answers.clear();
            }
            s.number
        };
        let (mut write, mut read) = ws?.split();
        self.log.ev("line_up", json!({"ms": t0.elapsed().as_millis() as u64, "number": number}));
        let writing = tokio::spawn(async move {
            let mut ping = tokio::time::interval(PING);
            loop {
                let m = tokio::select! {
                    t = to_send.recv() => match t {
                        Some(t) => Message::text(t),
                        None => break drop(write.close().await),
                    },
                    _ = ping.tick() => Message::Ping(Default::default()),
                };
                if write.send(m).await.is_err() {
                    break;
                }
            }
        });
        let r = loop {
            let m = match tokio::time::timeout(NO_LIFE, read.next()).await {
                Err(_) => break Err(anyhow::anyhow!("连接无响应")),
                Ok(None) => break Ok(()),
                Ok(Some(Err(e))) => break Err(e.into()),
                Ok(Some(Ok(m))) => m,
            };
            match m {
                Message::Text(t) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&t) {
                        self.pass_on(v);
                    }
                }
                Message::Close(c) => break c.map_or(Ok(()), |c| Err(anyhow::anyhow!("{} {}", c.code, c.reason))),
                _ => {}
            }
        };
        writing.abort();
        self.drop_line(number);
        r
    }

    /// Give this connection up. The next one gets another number.
    pub fn cut(&self) {
        let number = self.state.lock().unwrap().number;
        self.drop_line(number);
    }

    /// Whoever still waits for an answer on this connection finds the end of it.
    fn drop_line(&self, number: u64) {
        let mut s = self.state.lock().unwrap();
        if s.number == number {
            (s.out, s.born) = (None, None);
            s.lanes.clear();
            s.pending.clear();
            s.told.clear();
            s.once_answers.clear();
            if self.http.is_some() {
                s.number += 1;
            }
        }
    }

    fn pass_on(&self, v: Value) {
        let (kind, mut s) = (v["type"].as_str().unwrap_or("").to_string(), self.state.lock().unwrap());
        // an error may come without a name; it can only be about the one question there is, or about all of them
        let lanes: Vec<String> = match v["stream_id"].as_str() {
            Some(l) => vec![l.into()],
            None => s.lanes.keys().cloned().collect(),
        };
        for l in lanes {
            if last(&kind)
                && let Some((mut said, once)) = s.pending.remove(&l)
                && kind == "response.completed"
                && let Some(id) = v["response"]["id"].as_str()
            {
                said.extend(v["response"]["output"].as_array().into_iter().flatten().map(|item| Arc::<str>::from(item.to_string())));
                s.told.push_back((id.into(), said));
                if once {
                    s.once_answers.insert(id.into());
                }
                if s.told.len() > KEPT
                    && let Some((old, _)) = s.told.pop_front()
                {
                    s.once_answers.remove(&old);
                }
            }
            if let Some(tx) = s.lanes.get(&l) {
                let _ = tx.send(v.clone());
            }
            if last(&kind) {
                s.lanes.remove(&l);
            }
        }
    }

    /// One request with all that was said before it.
    fn tell_all(&self, http: &reqwest::Client, number: u64, mut body: Value) -> Result<Answer> {
        let (tx, events) = mpsc::unbounded_channel();
        let b = body.as_object_mut().context("请求格式错误")?;
        let (from, new) = (b.remove("previous_response_id"), b.remove("input"));
        let (mut said, lane) = {
            let mut s = self.state.lock().unwrap();
            if s.number != number {
                bail!("之前的对话已失效");
            }
            s.turn += 1;
            let before = match from.as_ref().and_then(Value::as_str) {
                Some(id) => s.told.iter().find(|t| t.0 == id).context("之前的对话已失效")?.1.clone(),
                None => vec![],
            };
            (before, format!("lane-{}", s.turn))
        };
        let written = |as_: fn(&mut Value)| new.as_ref().and_then(Value::as_array).into_iter().flatten().map(move |i| {
            let mut i = i.clone();
            as_(&mut i);
            Arc::<str>::from(i.to_string())
        });
        // The pictures are put into the request as they are, not read and written again each time. Keep the newest few verbatim; older
        // ones become short notes while every observation, tool result and thought stays in the history.
        let sent_new = written(as_sent).collect::<Vec<_>>();
        let kept_new = written(as_kept).collect::<Vec<_>>();
        let rest = body.to_string();
        let fresh = screens_in(&sent_new);
        let keep = KEPT_SCREENS.max(fresh);
        let mut wire_before = said.clone();
        let omitted_before = forget_old_screens(&mut wire_before, keep.saturating_sub(fresh));
        let mut wire_new = sent_new;
        // Pictures attached to the current question are all needed now, even when the caller asked for more than the history window.
        let omitted_new = forget_old_screens(&mut wire_new, fresh);
        let omitted = omitted_before + omitted_new;
        if omitted > 0 {
            self.log.ev("context_compacted", json!({"omitted": omitted, "kept_max": keep, "new": fresh}));
        }
        let whole = wire_before.into_iter().chain(wire_new).collect::<Vec<Arc<str>>>().join(",");
        let whole = format!("{{\"input\":[{whole}],{}", &rest[1..]);
        said.extend(kept_new);
        forget_old_screens(&mut said, keep);
        let (http, me) = (http.clone(), self.clone());
        let task = tokio::spawn(async move {
            let went = async {
                let req = http.post(&me.url).header(AUTHORIZATION, me.auth.header().await?).header("Content-Type", "application/json").body(whole);
                let r = req.send().await?;
                if !r.status().is_success() {
                    bail!("HTTP {}: {}", r.status(), r.text().await.unwrap_or_default().chars().take(300).collect::<String>());
                }
                let (mut buf, mut stream) = (vec![], r.bytes_stream());
                while let Some(chunk) = stream.next().await {
                    buf.extend_from_slice(&chunk?);
                    while let Some(p) = buf.iter().position(|&c| c == b'\n') {
                        let line: Vec<u8> = buf.drain(..=p).collect();
                        let Some(Ok(v)) = line.strip_prefix(b"data: ").map(serde_json::from_slice::<Value>) else { continue };
                        if v["type"] == "response.completed" {
                            me.keep(number, &v["response"], std::mem::take(&mut said));
                        }
                        // nobody waits for it any more: that also ends the request
                        if tx.send(v).is_err() {
                            return Ok(());
                        }
                    }
                }
                anyhow::Ok(())
            };
            if let Err(e) = went.await {
                let _ = tx.send(json!({"type": "error", "message": me.auth.redact(&format!("{e:#}"))}));
            }
        });
        Ok(Answer { lane, events, cancel: Some(task) })
    }

    /// This answer can be gone on from. All of it belongs to the conversation: DeepSeek turns down a request without the thoughts that
    /// led to an earlier step.
    fn keep(&self, number: u64, answer: &Value, mut said: Vec<Arc<str>>) {
        let Some(id) = answer["id"].as_str() else { return };
        said.extend(answer["output"].as_array().into_iter().flatten().map(|i| i.to_string().into()));
        let mut s = self.state.lock().unwrap();
        if s.number == number {
            s.told.push_back((id.into(), said));
            if s.told.len() > KEPT {
                s.told.pop_front();
            }
        }
    }

    /// Ask on the connection with this number. `not`: the lane of the answer it goes on from, which other questions may still need.
    pub fn ask(&self, number: u64, mut body: Value, not: Option<&str>) -> Result<Answer> {
        if let Some(http) = &self.http {
            return self.tell_all(http, number, body);
        }
        let b = body.as_object_mut().context("请求格式错误")?;
        let mut s = self.state.lock().unwrap();
        let out = s.out.clone().filter(|_| s.number == number).context("长连接已断开")?;
        let mut lanes = (s.turn..s.turn + LANES).map(|i| (i, format!("lane-{}", i % LANES)));
        let Some((i, lane)) = lanes.find(|(_, l)| !s.lanes.contains_key(l) && not != Some(l)) else {
            bail!("并发请求过多");
        };
        let from = b.get("previous_response_id").and_then(Value::as_str);
        let before = from.and_then(|id| s.told.iter().find(|t| t.0 == id)).map(|t| t.1.clone()).unwrap_or_default();
        let restart = from.is_some_and(|id| s.once_answers.contains(id));
        let input = b.get("input").and_then(Value::as_array).cloned().unwrap_or_default();
        let once = input.iter().any(|item| item["content"].as_array().into_iter().flatten().any(|part| part.get(ONCE).is_some()));
        let mut said = before.clone();
        said.extend(input.iter().cloned().map(|mut item| {
            as_kept(&mut item);
            Arc::<str>::from(item.to_string())
        }));
        forget_old_screens(&mut said, KEPT_SCREENS);
        if restart {
            // A previous_response_id would silently keep its replay at the service. Restart from the clean
            // transcript instead, preserving the task, observations and call/results without that attachment.
            let mut wire_before = before;
            let fresh: Vec<Arc<str>> = input.iter().map(|item| Arc::<str>::from(item.to_string())).collect();
            let fresh_screens = screens_in(&fresh);
            forget_old_screens(&mut wire_before, KEPT_SCREENS.saturating_sub(fresh_screens));
            let mut restored = wire_before.iter().map(|item| serde_json::from_str::<Value>(item)).collect::<serde_json::Result<Vec<_>>>()?;
            restored.extend(input);
            restored.retain(|item| item["type"] != "configuration_update");
            b.remove("previous_response_id");
            b.insert("input".into(), json!(restored));
            self.log.ev("context_rebased", json!({"reason": "one-shot pictures", "items": said.len()}));
        }
        b.get_mut("input").and_then(Value::as_array_mut).into_iter().flatten().for_each(as_sent);
        s.turn = (i + 1) % LANES;
        let (tx, events) = mpsc::unbounded_channel();
        s.lanes.insert(lane.clone(), tx);
        s.pending.insert(lane.clone(), (said, once));
        drop(s);
        b.insert("type".into(), json!("response.create"));
        b.insert("stream_id".into(), json!(lane));
        b.remove("stream");
        if out.send(body.to_string()).is_err() {
            let mut s = self.state.lock().unwrap();
            if s.number == number {
                s.lanes.remove(&lane);
                s.pending.remove(&lane);
            }
            bail!("长连接已断开");
        }
        Ok(Answer { lane, events, cancel: None })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Answers every question that comes over a WebSocket by what `reply` says: events, each some milliseconds after the one before.
    /// The lane is added to them. None: the connection breaks.
    pub async fn stand_in(reply: impl Fn(&Value) -> Option<Vec<(u64, Value)>> + Send + Sync + 'static) -> (String, mpsc::UnboundedReceiver<Value>) {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        let ((tx, rx), reply) = (mpsc::unbounded_channel(), Arc::new(reply));
        tokio::spawn(async move {
            while let Ok((s, _)) = server.accept().await {
                let (tx, reply) = (tx.clone(), reply.clone());
                tokio::spawn(async move {
                    let Ok(ws) = tokio_tungstenite::accept_async(s).await else { return };
                    let (mut write, mut read) = ws.split();
                    let (back, mut out) = mpsc::unbounded_channel::<Option<String>>();
                    tokio::spawn(async move {
                        while let Some(Some(t)) = out.recv().await {
                            if write.send(Message::text(t)).await.is_err() {
                                break;
                            }
                        }
                        let _ = write.close().await;
                    });
                    while let Some(Ok(m)) = read.next().await {
                        let Message::Text(t) = m else { continue };
                        let q: Value = serde_json::from_str(&t).unwrap();
                        let (lane, events, back) = (q["stream_id"].clone(), reply(&q), back.clone());
                        let _ = tx.send(q);
                        tokio::spawn(async move {
                            let Some(events) = events else { return drop(back.send(None)) };
                            for (ms, mut e) in events {
                                tokio::time::sleep(Duration::from_millis(ms)).await;
                                e["stream_id"] = lane.clone();
                                let _ = back.send(Some(e.to_string()));
                            }
                        });
                    }
                });
            }
        });
        (url, rx)
    }

    pub async fn connected(l: &Line) -> u64 {
        l.open();
        for _ in 0..200 {
            if let Some(n) = l.number() {
                return n;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no connection");
    }

    #[tokio::test]
    async fn several_questions_at_a_time_each_get_their_own_answer() {
        let dir = std::env::temp_dir().join(format!("auralis-line-{}", std::process::id()));
        let (url, mut got) = stand_in(|q| {
            let n = q["input"].as_u64().unwrap();
            (n < 9).then(|| vec![(80 / n, json!({"type": "response.created", "n": n})), (20, json!({"type": "response.completed", "n": n}))])
        })
        .await;
        let l = Line::new(&url, Auth::Key(crate::key::Key::fake("test")), Log::open(&dir, true).unwrap());
        assert!(l.number().is_none() && l.ask(1, json!({}), None).is_err(), "nothing without a connection");
        let n = connected(&l).await;
        let ask = |v: u64, not: Option<&str>| l.ask(n, json!({"input": v, "stream": true}), not).unwrap();
        let (mut a, mut b) = (ask(1, None), ask(4, Some("lane-1")));
        assert_eq!((a.lane.as_str(), b.lane.as_str()), ("lane-0", "lane-2"), "the lane that is still needed is left alone");
        for (x, n) in [(&mut b, 4), (&mut a, 1)] {
            for kind in ["response.created", "response.completed"] {
                let e = x.events.recv().await.unwrap();
                assert_eq!((e["type"].as_str(), e["n"].as_u64()), (Some(kind), Some(n)));
            }
            assert!(x.events.recv().await.is_none(), "that was all");
        }
        let q = got.recv().await.unwrap();
        assert_eq!((q["type"].as_str(), q.get("stream")), (Some("response.create"), None));
        // the connection breaks: whoever waits is told, and a new one gets another number
        let mut c = ask(9, None);
        assert!(c.events.recv().await.is_none() && l.number().is_none());
        assert!(connected(&l).await > n && l.ask(n, json!({}), None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wire_helpers_do_not_add_content_to_function_outputs() {
        let original = json!({"type": "function_call_output", "call_id": "c1", "output": "done"});
        for prepare in [as_sent, as_kept] {
            let mut message = original.clone();
            prepare(&mut message);
            assert_eq!(message, original, "a function result has no content field");
        }
    }

    #[tokio::test]
    async fn websocket_watch_is_not_inherited_by_the_next_answer() {
        let sequence = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (url, mut got) = stand_in(move |_| {
            let n = sequence.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            Some(vec![(0, json!({"type": "response.completed", "response": {
                "id": format!("r{n}"),
                "output": [{"type": "function_call", "call_id": format!("c{n}"), "name": "click", "arguments": "{}"}]
            }}))])
        }).await;
        let dir = std::env::temp_dir().join(format!("auralis-once-line-{}", std::process::id()));
        let line = Line::new(&url, Auth::Key(crate::key::Key::fake("test")), Log::open(&dir, true).unwrap());
        let number = connected(&line).await;
        let mut requests = vec![];
        for n in 1..=4 {
            let mut body = json!({"stream": true, "input": []});
            let input = body["input"].as_array_mut().unwrap();
            if n > 1 {
                input.push(json!({"type": "function_call_output", "call_id": format!("c{}", n - 1), "output": "done"}));
            }
            let mut content = vec![json!({"type": "input_text", "text": format!("task observation {n}")})];
            if n == 2 {
                content.push(json!({"type": "input_text", "text": "private replay note", ONCE: true}));
                content.push(json!({"type": "input_image", "image_url": "data:image/jpeg;base64,replay", ONCE: true}));
            }
            content.push(json!({"type": "input_image", "image_url": format!("data:image/jpeg;base64,current-{n}")}));
            input.push(json!({"role": "user", "content": content}));
            if n > 1 {
                body["previous_response_id"] = json!(format!("r{}", n - 1));
            }
            let mut answer = line.ask(number, body, None).unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                while answer.events.recv().await.is_some() {}
            }).await.unwrap();
            requests.push(got.recv().await.unwrap());
        }
        assert!(requests.iter().all(|q| !q.to_string().contains("\"once\"")), "internal fields must never go on the wire");
        assert_eq!(requests[1]["previous_response_id"], "r1", "watch can use the preceding normal context");
        assert!(requests[1].to_string().contains("private replay note"), "the watch request needs its replay");
        let next = &requests[2];
        assert!(next.get("previous_response_id").is_none(), "the next request must not continue the response chain containing replay");
        let text = next.to_string();
        assert!(!text.contains("private replay note") && !text.contains("base64,replay"), "{text}");
        assert!(text.contains("task observation 1") && text.contains("task observation 2") && text.contains("current-2"), "the task and ordinary screenshots must survive");
        assert!(text.contains("\"call_id\":\"c1\"") && text.contains("\"call_id\":\"c2\""), "call/result context must survive");
        assert!(next["input"].as_array().unwrap().iter().filter(|item| item["type"] == "function_call_output").all(|item| item.get("content").is_none()));
        assert_eq!(requests[3]["previous_response_id"], "r3", "ordinary turns can resume using the server chain");
        line.cut();
        assert!(line.state.lock().unwrap().told.is_empty(), "disconnect must release retained screenshots");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn old_pictures_are_omitted_without_losing_the_conversation() {
        let user = |text: &str, image: Option<&str>| {
            let mut content = vec![json!({"type": "input_text", "text": text})];
            if let Some(url) = image {
                content.push(json!({"type": "input_image", "image_url": url, "detail": "original"}));
            }
            Arc::<str>::from(json!({"role": "user", "content": content}).to_string())
        };
        let mut said = vec![
            user("the first observation must stay", Some("data:image/jpeg;base64,old-1")),
            user("the second observation must stay", Some("data:image/jpeg;base64,old-2")),
            user("the newest observation", Some("data:image/jpeg;base64,new-3")),
            Arc::<str>::from(json!({"type": "function_call_output", "call_id": "c1", "output": "done"}).to_string()),
        ];

        let removed = forget_old_screens(&mut said, 2);

        assert_eq!(removed, 1);
        let joined = said.iter().map(|s| s.as_ref()).collect::<Vec<_>>().join("\n");
        assert!(joined.contains("the first observation must stay"), "{joined}");
        assert!(joined.contains("the second observation must stay"), "{joined}");
        assert!(joined.contains("the newest observation"), "{joined}");
        assert!(joined.contains(OMITTED_SCREEN), "{joined}");
        assert_eq!(joined.matches("\"type\":\"input_image\"").count(), 2, "{joined}");
        assert!(joined.contains("old-2") && joined.contains("new-3") && !joined.contains("old-1"), "{joined}");
        assert!(said.iter().all(|s| serde_json::from_str::<Value>(s).is_ok()), "history must stay valid JSON for the next request");
    }

    /// Wait until a complete request was received, then stay silent until the client closes its socket.
    async fn silent_http_line(stream_started: bool) -> (Line, tokio::sync::oneshot::Receiver<()>, tokio::sync::oneshot::Receiver<()>, std::path::PathBuf) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/responses", server.local_addr().unwrap());
        let (received, ready) = tokio::sync::oneshot::channel();
        let (closed, gone) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut socket, _) = server.accept().await.unwrap();
            let mut request = vec![];
            loop {
                assert!(socket.read_buf(&mut request).await.unwrap() > 0);
                let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                let head = String::from_utf8_lossy(&request[..at]).to_ascii_lowercase();
                let length = head.lines().find_map(|l| l.strip_prefix("content-length:")).unwrap().trim().parse::<usize>().unwrap();
                if request.len() >= at + 4 + length {
                    break;
                }
            }
            if stream_started {
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"type\":\"response.created\"}\n\n").await.unwrap();
            }
            let _ = received.send(());
            let mut byte = [0; 1];
            let ended = socket.read(&mut byte).await;
            assert!(matches!(ended, Ok(0) | Err(_)), "the cancelled request must close the underlying connection");
            let _ = closed.send(());
        });
        let dir = std::env::temp_dir().join(format!("auralis-cancel-http-{stream_started}-{}", std::process::id()));
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let line = Line::telling_all(&url, Auth::Key(crate::key::Key::fake("test")), Log::open(&dir, true).unwrap(), http);
        (line, ready, gone, dir)
    }

    #[tokio::test]
    async fn dropping_a_stateless_answer_cancels_while_response_headers_are_pending() {
        let (line, ready, gone, dir) = silent_http_line(false).await;
        let answer = line.ask(line.number().unwrap(), json!({"model":"fake", "input":[]}), None).unwrap();
        tokio::time::timeout(Duration::from_secs(3), ready).await.unwrap().unwrap();
        drop(answer);
        tokio::time::timeout(Duration::from_secs(3), gone).await.expect("cancellation must not wait for an HTTP response").unwrap();
        assert!(line.state.lock().unwrap().told.is_empty());
        drop(line);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn dropping_a_stateless_answer_cancels_while_the_next_stream_chunk_is_pending() {
        let (line, ready, gone, dir) = silent_http_line(true).await;
        let mut answer = line.ask(line.number().unwrap(), json!({"model":"fake", "input":[]}), None).unwrap();
        tokio::time::timeout(Duration::from_secs(3), ready).await.unwrap().unwrap();
        let created = tokio::time::timeout(Duration::from_secs(3), answer.events.recv()).await.unwrap().unwrap();
        assert_eq!(created["type"], "response.created");
        drop(answer);
        tokio::time::timeout(Duration::from_secs(3), gone).await.expect("cancellation must not wait for another SSE chunk").unwrap();
        assert!(line.state.lock().unwrap().told.is_empty());
        drop(line);
        let _ = std::fs::remove_dir_all(dir);
    }
}
