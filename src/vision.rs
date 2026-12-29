//! Requests to the model: what is new and a screenshot in, streamed function calls out. They go on one from the other over the
//! connection of `conversation.rs`. Without it every request stands for itself and brings along all that is known.
// The screen-replay/watch attachment support in this file is adapted from SayHand's MIT-licensed `src/vision.rs`
// (Copyright (c) 2026 Lenfaa); see LICENSE-SAYHAND.txt.
use crate::action::{ACT, WATCH, Action, aside, draws, ends_the_answer, fields, how_to_write, is_step, quick_tools, steps, tools};
use crate::auth::Auth;
use crate::config::{Api, Provider};
use crate::frame::{FULL, Frame};
use crate::ledger::{Hold, token_cost};
use crate::conversation::{Answer, Line, ONCE, as_sent};
use crate::prompts::{Case, Prompts};
use crate::crops::{self, Strip, View};
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use futures_util::StreamExt;
use reqwest::header::AUTHORIZATION;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

pub enum ModelEv {
    /// Target coordinates are known; the rest of the arguments may still be streaming.
    Aim { x: i32, y: i32 },
    /// A mark or an answer as far as it has arrived.
    Growing { action: Action },
    /// All arguments are complete. `call`: by this name its result is reported.
    Call { action: Action, call: String },
    /// Another call after the first one is on its way.
    Coming,
    /// It is at work, for example thinking. Only told of a model that streams it.
    Alive,
    /// One call or one step of a list is complete and cannot be read: what it called it, all that it wrote, and the id of the call. What came
    /// before it counts; what comes after it in the list relies on it and is left out.
    Misread { name: String, written: String, call: String },
    /// `calls`: all function calls by their ids and names, whatever became of them. `tokens`: how long the conversation is with this answer.
    /// `place`: where it can be gone on from, if it came over the line.
    End { ms: u64, usage: Value, usd: f64, tier: String, calls: Vec<(String, String)>, tokens: u64, place: Option<Place> },
    Failed(String),
}

/// An answer that the conversation can go on from.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// The number of the connection.
    pub conn: u64,
    pub response: String,
    pub lane: String,
}

/// A question over the line.
#[derive(Clone)]
pub struct Link {
    pub conn: u64,
    /// The answer it goes on from; None: a conversation begins with it.
    pub from: Option<Place>,
    /// What became of the function calls of that answer: their ids and results.
    pub results: Vec<(String, String)>,
    /// So far the model was told to think first.
    pub thinking: bool,
}

#[derive(Clone)]
pub struct Ask {
    /// None: a quick question that only needs the words.
    pub frame: Option<Arc<Frame>>,
    /// Earlier screens the model wanted to see again: their numbers and JPEGs.
    pub back: Vec<(i32, Arc<Vec<u8>>)>,
    pub text: String,
    /// For quick questions: something of ours is on the screen, and something was.
    pub marks: (bool, bool),
    /// Parts of the screen that go along, enlarged.
    pub views: Vec<View>,
    /// How a place has looked that the model wanted to watch.
    pub film: Option<Strip>,
    /// Take the time to plan before answering.
    pub think: bool,
    /// Retry without model reasoning, even when the provider normally reasons a little before acting.
    pub plain: bool,
    /// The size of the picture.
    pub size: (u32, u32),
    /// None: a question that stands for itself.
    pub link: Option<Link>,
}

impl Ask {
    /// How many pictures go with this question.
    pub fn images(&self) -> usize {
        self.frame.is_some() as usize + self.back.len() + self.views.len() + self.film.as_ref().is_some_and(|f| !f.px.is_empty()) as usize
    }

    /// A question that only needs the words.
    pub fn quick(text: String, marks: (bool, bool)) -> Self {
        Self { frame: None, back: vec![], text, marks, views: vec![], film: None, think: false, plain: false, size: (1920, 1080), link: None }
    }
}

/// The longest silence of a request before the connection counts as dead: thinking makes none of it visible.
const SILENT: Duration = Duration::from_secs(12);
const SILENT_THINKING: Duration = Duration::from_secs(60);

/// Rules and functions as sent with every request, for inspection.
pub fn fixed_part(p: &Prompts, case: Case) -> Value {
    json!({"instructions": p.main(case), "tools": tools(p, case), "quick_instructions": p.quick(true, true, case.whole), "quick_tools": quick_tools(p, true, true)})
}

fn url(jpeg: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(jpeg))
}

const ENCODED_CACHE_SIZE: usize = 8;

struct EncodedImage {
    jpeg: Arc<Vec<u8>>,
    data_url: Arc<str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RenderKey {
    Whole { size: (u32, u32) },
    View { area: [u32; 4], size: (u32, u32), ring: Option<(i32, i32)> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    frame: usize,
    quality: u8,
    render: RenderKey,
}

struct CacheEntry {
    key: CacheKey,
    /// Identity only: an entry must not keep the frame pixels alive.
    frame: Weak<Frame>,
    image: Arc<EncodedImage>,
}

struct CacheInner {
    entries: VecDeque<CacheEntry>,
    capacity: usize,
    stats: CacheStats,
}

/// Hit, miss, and eviction counters, either cumulative or for one encoding pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}

impl CacheStats {
    fn add(&mut self, other: Self) {
        self.hits += other.hits;
        self.misses += other.misses;
        self.evictions += other.evictions;
    }
}

/// A small bounded LRU of JPEG bytes and their data URLs for immutable `Arc<Frame>` values.
#[derive(Clone)]
pub struct EncodedCache {
    inner: Arc<Mutex<CacheInner>>,
}

impl Default for EncodedCache {
    fn default() -> Self {
        Self::new(ENCODED_CACHE_SIZE)
    }
}

impl EncodedCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(CacheInner {
                entries: VecDeque::with_capacity(capacity.max(1)),
                capacity: capacity.max(1),
                stats: CacheStats::default(),
            })),
        }
    }

    pub fn stats(&self) -> CacheStats {
        self.inner.lock().unwrap().stats
    }

    fn whole(&self, frame: &Arc<Frame>, quality: u8, size: (u32, u32)) -> Result<(Arc<EncodedImage>, CacheStats)> {
        let key = CacheKey { frame: Arc::as_ptr(frame) as usize, quality, render: RenderKey::Whole { size } };
        self.encoded(frame, key, || frame.jpeg_in(quality, size))
    }

    fn view(&self, frame: &Arc<Frame>, view: &View, quality: u8) -> Result<(Arc<EncodedImage>, CacheStats)> {
        let key = CacheKey {
            frame: Arc::as_ptr(frame) as usize,
            quality,
            render: RenderKey::View { area: view.area, size: view.size, ring: view.ring },
        };
        self.encoded(frame, key, || view.jpeg(frame, quality))
    }

    fn encoded(&self, frame: &Arc<Frame>, key: CacheKey, encode: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Arc<EncodedImage>, CacheStats)> {
        {
            let mut state = self.inner.lock().unwrap();
            if let Some(image) = take_cached(&mut state.entries, key, frame) {
                state.stats.hits += 1;
                return Ok((image, CacheStats { hits: 1, ..CacheStats::default() }));
            }
            state.stats.misses += 1;
        }

        // Encode without holding the lock: other requests can keep using the cache meanwhile.
        let jpeg = Arc::new(encode()?);
        let image = Arc::new(EncodedImage { data_url: Arc::from(url(&jpeg)), jpeg });
        let mut state = self.inner.lock().unwrap();
        state.entries.retain(|entry| entry.key != key);
        state.entries.push_back(CacheEntry { key, frame: Arc::downgrade(frame), image: image.clone() });
        let mut evictions = 0;
        while state.entries.len() > state.capacity {
            state.entries.pop_front();
            state.stats.evictions += 1;
            evictions += 1;
        }
        Ok((image, CacheStats { misses: 1, evictions, ..CacheStats::default() }))
    }
}

/// Find a live entry, promote it to newest, and return the immutable encoded image.
fn take_cached(entries: &mut VecDeque<CacheEntry>, key: CacheKey, frame: &Arc<Frame>) -> Option<Arc<EncodedImage>> {
    let index = entries.iter().position(|entry| {
        entry.key == key && entry.frame.upgrade().is_some_and(|old| Arc::ptr_eq(&old, frame))
    })?;
    let entry = entries.remove(index)?;
    let image = entry.image.clone();
    entries.push_back(entry);
    Some(image)
}

/// The pictures of one question as data URLs.
#[derive(Default)]
struct Pictures {
    now: Option<Arc<EncodedImage>>,
    back: Vec<(i32, String)>,
    views: Vec<(View, Arc<EncodedImage>)>,
    /// What it says, and the picture if there is one.
    film: Option<(String, Option<String>)>,
}

/// Every request brings its own credentials.
pub fn client() -> Result<reqwest::Client> {
    Ok(crate::proxy::client()
        // the APIs never redirect; whatever does shall not get a screenshot
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(SILENT_THINKING)
        .pool_idle_timeout(Duration::from_secs(300))
        .http2_keep_alive_interval(Duration::from_secs(20))
        .http2_keep_alive_while_idle(true)
        .build()?)
}

#[derive(Clone)]
pub struct Vision {
    pub http: reqwest::Client,
    pub auth: Auth,
    pub provider: Provider,
    pub quality: u8,
    pub prompts: Arc<Prompts>,
    pub case: Case,
    /// For one long conversation.
    pub line: Option<Line>,
    pub cache: EncodedCache,
}

/// Where the pieces of an answer come from.
enum Pieces {
    Http { buf: Vec<u8>, stream: std::pin::Pin<Box<dyn futures_util::Stream<Item = reqwest::Result<bytes::Bytes>> + Send>> },
    Line(Answer),
}

impl Pieces {
    /// None: that was all.
    async fn next(&mut self) -> Result<Option<Value>> {
        match self {
            Self::Line(a) => Ok(Some(a.events.recv().await.context("连接已断开")?)),
            Self::Http { buf, stream } => loop {
                while let Some(p) = buf.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=p).collect();
                    if let Some(Ok(v)) = line.strip_prefix(b"data: ").map(serde_json::from_slice::<Value>) {
                        return Ok(Some(v));
                    }
                }
                match stream.next().await {
                    Some(chunk) => buf.extend_from_slice(&chunk?),
                    None => return Ok(None),
                }
            },
        }
    }
}

struct Call {
    item: String,
    id: String,
    name: String,
    args: String,
    aimed: bool,
    sent: bool,
    grown: Option<Action>,
}

/// Puts the function calls of one answer together while they stream in.
#[derive(Default)]
pub struct Reader {
    /// The model may write what the functions do not allow. Then it is told so, and the rest of the answer counts.
    lenient: bool,
    /// Something could not be read, and what follows would rely on it.
    broken: bool,
    calls: Vec<Call>,
    /// Calls that bring a list of steps. Each step then counts as a call.
    lists: Vec<List>,
    all: Vec<(String, String)>,
}

#[derive(Default, Clone)]
struct List {
    item: String,
    call: String,
    /// What has arrived of it.
    args: String,
    /// So many of its steps are in `all` already.
    counted: usize,
}

impl Reader {
    fn lenient() -> Self {
        Self { lenient: true, ..Self::default() }
    }

    fn over(&self) -> bool {
        self.broken || self.calls.iter().any(|c| ends_the_answer(&c.name))
    }

    /// Calls came, but none that could be used.
    fn useless(&self) -> bool {
        !self.lenient && !(self.calls.is_empty() && self.lists.is_empty()) && self.calls.iter().all(|c| !c.sent)
    }

    /// One event of the stream.
    pub fn feed(&mut self, e: &Value, on: &mut impl FnMut(ModelEv)) -> Result<()> {
        let ty = e["type"].as_str().unwrap_or("");
        if ty == "response.output_item.added" {
            if e["item"]["type"] == "function_call" {
                let s = |k: &str| e["item"][k].as_str().unwrap_or("").to_string();
                if s("name") == ACT {
                    self.lists.push(List { item: s("id"), call: s("call_id"), ..List::default() });
                    return Ok(());
                }
                self.all.push((s("call_id"), s("name")));
                if !self.over() {
                    self.calls.push(Call { item: s("id"), id: s("call_id"), name: s("name"), args: String::new(), aimed: false, sent: false, grown: None });
                    if self.calls.len() > 1 {
                        on(ModelEv::Coming);
                    }
                }
            }
            return Ok(());
        }
        if !matches!(ty, "response.function_call_arguments.delta" | "response.function_call_arguments.done") {
            return Ok(());
        }
        let (id, finished) = (e["item_id"].as_str().unwrap_or(""), ty.ends_with("done"));
        let add = |args: &mut String| {
            if finished {
                *args = e["arguments"].as_str().unwrap_or("").into();
            } else {
                *args += e["delta"].as_str().unwrap_or("");
            }
        };
        if let Some(n) = self.lists.iter().position(|l| l.item == id) {
            add(&mut self.lists[n].args);
            let List { call, args, .. } = self.lists[n].clone();
            if self.lenient && finished && steps(&args).is_empty() {
                self.all.push((call.clone(), ACT.into()));
                on(ModelEv::Misread { name: ACT.into(), written: args, call });
                return Ok(());
            }
            for (i, (text, whole)) in steps(&args).into_iter().enumerate() {
                let item = format!("{id}#{i}");
                let k = match self.calls.iter().position(|c| c.item == item) {
                    Some(k) => k,
                    None => {
                        let name = fields(text).closed.get("do").and_then(Value::as_str).map(String::from);
                        // one that never says what kind of step it is
                        let Some(name) = name.or((self.lenient && whole).then(String::new)) else { break };
                        // one that is left out comes by here again with every piece that arrives
                        if i >= self.lists[n].counted {
                            self.lists[n].counted = i + 1;
                            self.all.push((call.clone(), name.clone()));
                        }
                        // a name or a note counts wherever it stands
                        if self.over() && !aside(&name) {
                            continue;
                        }
                        self.calls.push(Call { item, id: call.clone(), name, args: String::new(), aimed: false, sent: false, grown: None });
                        self.calls.len() - 1
                    }
                };
                self.calls[k].args = text.into();
                if self.calls.len() > 1 {
                    on(ModelEv::Coming);
                }
                if !self.calls[k].sent {
                    self.advance(k, whole, on)?;
                }
            }
            return Ok(());
        }
        if self.calls.len() > 1 {
            on(ModelEv::Coming);
        }
        let Some(k) = self.calls.iter().position(|c| c.item == id) else { return Ok(()) };
        add(&mut self.calls[k].args);
        self.advance(k, finished, on)
    }

    /// More of this call has arrived.
    fn advance(&mut self, k: usize, finished: bool, on: &mut impl FnMut(ModelEv)) -> Result<()> {
        let (c, lenient) = (&mut self.calls[k], self.lenient);
        let all = fields(&c.args);
        let f = &all.closed;
        let n = |k: &str| f.get(k).and_then(Value::as_f64).map(|v| v.round() as i32);
        // for a mark, x and y say where to write, not where the pointer has to go
        let presses = !draws(&c.name) && !matches!(c.name.as_str(), "look_closer" | WATCH) && (!lenient || is_step(&c.name));
        if !c.aimed && presses && let (Some(x), Some(y)) = (n("x"), n("y")) {
            c.aimed = true;
            on(ModelEv::Aim { x, y });
        }
        if !c.sent {
            let read = Action::from_fields(&c.name, f).or_else(|| lenient.then(|| Action::mended(&c.name, f))?);
            match read.filter(|a| !lenient || *a != Action::LookCloser { part: None }) {
                // these have no fields, so only trust them once their (empty) arguments are complete
                Some(action) if finished || !matches!(action, Action::Done | Action::LookCloser { .. } | Action::Release) => {
                    c.sent = true;
                    on(ModelEv::Call { action, call: c.id.clone() });
                }
                Some(_) => {}
                None => {
                    if let Some(action) = Action::growing(&c.name, &all).filter(|a| c.grown.as_ref() != Some(a)) {
                        c.grown = Some(action.clone());
                        on(ModelEv::Growing { action });
                    }
                }
            }
        }
        if finished && !c.sent {
            if let Some(action) = c.grown.take() {
                // several calls at a time may be sloppy; what is on the screen already is good enough
                c.sent = true;
                on(ModelEv::Call { action, call: c.id.clone() });
            } else if lenient {
                c.sent = true;
                self.broken |= !draws(&c.name) && !aside(&c.name);
                on(ModelEv::Misread { name: c.name.clone(), written: c.args.clone(), call: c.id.clone() });
            } else if !draws(&c.name) {
                bail!("无法识别的动作 {}", c.name);
            }
        }
        Ok(())
    }
}

impl Vision {
    /// The size in which the model gets to see this. `small`: as small as is enough to find the way.
    pub fn size(&self, f: &Frame, small: bool) -> (u32, u32) {
        match self.provider.api {
            _ if small => f.size_in(self.provider.small_height),
            Api::OpenAi => f.size_in(FULL),
            Api::DeepSeek => crops::kept(f.w, f.h, 1.0),
        }
    }

    /// It may write steps that do not exist, and can be told so.
    pub fn lenient(&self) -> bool {
        self.provider.api == Api::DeepSeek
    }

    /// What to tell it about a step that could not be read.
    pub fn how_to_write(&self, name: &str) -> String {
        how_to_write(name, &tools(&self.prompts, self.case))
    }

    /// Runs one request. `on(uploaded_size, event)` is called for every useful piece as it arrives.
    pub async fn ask(&self, ask: Ask, hold: Hold, mut on: impl FnMut((u32, u32), ModelEv)) {
        let mut size = ask.size;
        if let Err(e) = self.run(ask, hold, &mut size, &mut on).await {
            on(size, ModelEv::Failed(self.auth.redact(&format!("{e:#}"))));
        }
    }

    /// Open the TLS connection ahead of the first request.
    pub async fn warm(&self) {
        let b = &self.provider;
        if let Ok(auth) = self.auth.header().await {
            let _ = self.http.get(b.at(&if b.api == Api::OpenAi { format!("models/{}", b.model) } else { "models".into() })).header(AUTHORIZATION, auth).send().await;
        }
    }

    /// One request by itself. On the plan two things can be put right, each once: the tier and the token.
    async fn send(&self, mut body: Value) -> Result<reqwest::Response> {
        let mut renewed = false;
        for _ in 0..3 {
            let auth = self.auth.header().await?;
            let resp = self.http.post(self.provider.at("responses")).header(AUTHORIZATION, auth.clone()).json(&body).send().await?;
            let st = resp.status();
            if st.is_success() {
                return Ok(resp);
            }
            let t = resp.text().await.unwrap_or_default();
            if let Some(p) = self.auth.plan()
                && p.refused(st, &t, &mut body, &auth, &mut renewed).await?
            {
                continue;
            }
            bail!("HTTP {st}: {}", t.chars().take(300).collect::<String>());
        }
        bail!("请求多次被拒绝")
    }

    fn body(&self, a: &Ask, see: &Pictures) -> Value {
        let m = &self.provider;
        // OpenAI remembers the conversation: the setting it began with stays, or everything before would have to be read anew
        let remembers = m.api == Api::OpenAi;
        // a quick question has to be quick
        let effort = if !remembers && (a.frame.is_none() || a.plain) { "none" } else if a.think && (a.link.is_none() || !remembers) { &m.think } else { &m.effort };
        let mut b = json!({"model": m.model, "stream": true, "reasoning": {"effort": effort}, "tool_choice": "required"});
        let mut set = |k: &str, v: Value| drop(b.as_object_mut().expect("object").insert(k.into(), v));
        if remembers {
            set("store", json!(false));
            set("service_tier", json!(m.tier));
            set("parallel_tool_calls", json!(a.frame.is_some()));
        }
        if a.frame.is_none() {
            set("instructions", json!(self.prompts.quick(a.marks.0, a.marks.1, self.case.whole)));
            set("tools", quick_tools(&self.prompts, a.marks.0, a.marks.1));
            set("input", json!(a.text));
            return b;
        }
        let mut input = vec![];
        if let Some(l) = &a.link {
            if let Some(p) = &l.from {
                set("previous_response_id", json!(p.response));
            }
            input.extend(l.results.iter().map(|(id, r)| json!({"type": "function_call_output", "call_id": id, "output": r})));
            if remembers && a.think != l.thinking {
                input.push(json!({"type": "configuration_update", "reasoning": {"effort": if a.think { &m.think } else { &m.effort }}}));
            }
        }
        let mut content = vec![json!({"type": "input_text", "text": a.text})];
        let picture = |text: String, url: &str| [json!({"type": "input_text", "text": text}), json!({"type": "input_image", "image_url": url, "detail": "original"})];
        for (id, url) in &see.back {
            content.extend(picture(format!("Earlier screen {id}, only to look at:"), url));
        }
        for (view, image) in &see.views {
            content.extend(picture(view.text.clone(), image.data_url.as_ref()).map(|mut part| {
                if view.once {
                    part[ONCE] = json!(true);
                }
                part
            }));
        }
        if let Some((text, url)) = &see.film {
            content.extend(picture(text.clone(), url.as_deref().unwrap_or("")).into_iter().take(1 + url.is_some() as usize).map(|mut part| {
                part[ONCE] = json!(true);
                part
            }));
        }
        // the whole screen comes last: on it the model says where to press
        if let Some(image) = &see.now {
            content.extend(picture(format!("Screen now, {}x{} pixels:", a.size.0, a.size.1), image.data_url.as_ref()));
        }
        input.push(json!({"role": "user", "content": content}));
        set("instructions", json!(self.prompts.main(self.case)));
        set("tools", tools(&self.prompts, self.case));
        set("input", json!(input));
        b
    }

    /// An error inside of an answer. Err: nothing more is to be sent on the plan.
    fn told(&self, error: &Value) -> Result<()> {
        let Some(p) = self.auth.plan() else { return Ok(()) };
        if let Some(l) = self.line.as_ref().filter(|_| error["status"] == 401) {
            // the token of this connection has ended; the next one gets a new token
            l.cut();
        }
        p.told(error)
    }

    async fn run(&self, mut a: Ask, hold: Hold, size: &mut (u32, u32), on: &mut impl FnMut((u32, u32), ModelEv)) -> Result<()> {
        let t0 = Instant::now();
        let (quality, frame, back, views, film) =
            (self.quality, a.frame.clone(), std::mem::take(&mut a.back), std::mem::take(&mut a.views), std::mem::take(&mut a.film));
        let silent = if a.think || self.provider.ponders() { SILENT_THINKING } else { SILENT };
        *size = a.size;
        let whole = a.size;
        let cache = self.cache.clone();
        let (see, cache_used) = tokio::task::spawn_blocking(move || {
            let mut see = Pictures { back: back.iter().map(|(id, jpeg)| (*id, url(jpeg))).collect(), ..Pictures::default() };
            let mut used = CacheStats::default();
            if let Some(f) = frame {
                let (image, report) = cache.whole(&f, quality, whole)?;
                see.now = Some(image);
                used.add(report);
                for v in views {
                    let (image, report) = cache.view(&f, &v, quality)?;
                    used.add(report);
                    see.views.push((v, image));
                }
            }
            see.film = film
                .map(|strip| {
                    let picture = (!strip.px.is_empty()).then(|| strip.jpeg(quality).map(|jpeg| url(&jpeg))).transpose()?;
                    anyhow::Ok((strip.text, picture))
                })
                .transpose()?;
            anyhow::Ok((see, used))
        })
        .await??;
        let kb = see
            .now
            .iter()
            .map(|image| image.data_url.len())
            .chain(see.views.iter().map(|v| v.1.data_url.len()))
            .chain(see.film.iter().filter_map(|f| f.1.as_ref()).map(String::len))
            .sum::<usize>()
            / 1024;
        let encoded = t0.elapsed().as_millis() as u64;
        let mut body = self.body(&a, &see);
        if let Some(p) = self.auth.plan() {
            p.fit(&mut body)?;
        }
        let (mut server, mut headers) = (None, None);
        let mut pieces = match &a.link {
            Some(l) => Pieces::Line(self.line.as_ref().context("长连接不可用")?.ask(l.conn, body, l.from.as_ref().map(|p| p.lane.as_str()))?),
            None => {
                if let Some(input) = body["input"].as_array_mut() {
                    input.iter_mut().for_each(as_sent);
                }
                let resp = tokio::time::timeout(silent, self.send(body)).await.context("请求超时")??;
                server = resp.headers().get("openai-processing-ms").and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
                headers = Some(t0.elapsed().as_millis() as u64);
                Pieces::Http { buf: vec![], stream: Box::pin(resp.bytes_stream()) }
            }
        };

        let mut reader = if self.lenient() { Reader::lenient() } else { Reader::default() };
        let mut hold = Some(hold);
        while let Some(e) = tokio::time::timeout(silent, pieces.next()).await.context("回答中断")?? {
            headers.get_or_insert_with(|| t0.elapsed().as_millis() as u64);
            match e["type"].as_str().unwrap_or("") {
                ty @ ("response.completed" | "response.incomplete" | "response.failed") => {
                    let r = &e["response"];
                    let tier = r["service_tier"].as_str().unwrap_or(&self.provider.tier).to_string();
                    // the plan does not say which tier it used, so its worth is reckoned by the one asked for
                    let paid = if self.auth.plan().is_some() { &self.provider.tier } else { &tier };
                    let (u, worth) = (&r["usage"], token_cost(&self.provider.model, &self.provider.price, paid, &r["usage"]));
                    let usd = if self.auth.plan().is_some() { 0.0 } else { worth };
                    let usage = json!({"in": u["input_tokens"], "cached": u["input_tokens_details"]["cached_tokens"], "written": u["input_tokens_details"]["cache_write_tokens"],
                        "out": u["output_tokens"], "thought": u["output_tokens_details"]["reasoning_tokens"], "kb": kb, "encoded_ms": encoded, "headers_ms": headers, "server_ms": server,
                        "cache_hits": cache_used.hits, "cache_misses": cache_used.misses, "cache_evictions": cache_used.evictions});
                    if let Some(h) = hold.take() {
                        let mut info = json!({"model": self.provider.model, "tier": tier, "usage": usage});
                        if self.auth.plan().is_some() {
                            info["worth"] = json!(worth);
                        }
                        h.settle(usd, info);
                    }
                    if ty != "response.completed" {
                        self.told(&r["error"])?;
                        bail!("{ty}: {}", r["error"]);
                    }
                    if reader.useless() {
                        bail!("标注无法绘制");
                    }
                    let tokens = u["input_tokens"].as_u64().unwrap_or(0) + u["output_tokens"].as_u64().unwrap_or(0);
                    let place = match (&a.link, &pieces, r["id"].as_str()) {
                        (Some(l), Pieces::Line(p), Some(id)) => Some(Place { conn: l.conn, response: id.into(), lane: p.lane.clone() }),
                        _ => None,
                    };
                    on(*size, ModelEv::End { ms: t0.elapsed().as_millis() as u64, usage, usd, tier, calls: std::mem::take(&mut reader.all), tokens, place });
                    return Ok(());
                }
                "error" => {
                    self.told(&e)?;
                    bail!("{}", e.to_string().chars().take(300).collect::<String>())
                }
                _ => {
                    if self.lenient() {
                        on(*size, ModelEv::Alive);
                    }
                    reader.feed(&e, &mut |e| on(*size, e))?
                }
            }
        }
        Err(anyhow!("连接提前结束"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed calls (name, arguments) piece by piece, `n` characters at a time, and write down what comes out.
    fn read(calls: &[(&str, &str)], n: usize) -> Vec<String> {
        read_with(Reader::default(), calls, n)
    }

    fn read_with(mut r: Reader, calls: &[(&str, &str)], n: usize) -> Vec<String> {
        let mut out = vec![];
        let mut on = |e: ModelEv| {
            out.push(match e {
                ModelEv::Coming => return,
                ModelEv::Aim { x, y } => format!("aim {x},{y}"),
                ModelEv::Growing { action } => format!("+{}", action.describe()),
                ModelEv::Call { action, call } => {
                    assert!(call.starts_with("call_"));
                    action.describe()
                }
                ModelEv::Misread { name, written, call } => {
                    assert!(call.starts_with("call_") && written.starts_with('{'));
                    format!("? {name}")
                }
                _ => unreachable!(),
            })
        };
        for (i, (name, args)) in calls.iter().enumerate() {
            let id = format!("fc_{i}");
            r.feed(&json!({"type": "response.output_item.added", "item": {"type": "function_call", "id": id, "call_id": format!("call_{i}"), "name": name}}), &mut on).unwrap();
            for d in args.chars().collect::<Vec<_>>().chunks(n) {
                r.feed(&json!({"type": "response.function_call_arguments.delta", "item_id": id, "delta": d.iter().collect::<String>()}), &mut on).unwrap();
            }
            r.feed(&json!({"type": "response.function_call_arguments.done", "item_id": id, "arguments": args}), &mut on).unwrap();
        }
        out
    }

    const LABEL: &str = r#"{"id":"t1","x":700,"y":80,"with":"c1","size":"auto","color":"auto","plate":"auto","stay":"keep","text":"点这里"}"#;

    #[test]
    fn a_click_is_aimed_before_it_is_complete() {
        let out = read(&[("scroll", r#"{"x":10,"y":20,"direction":"down","notches":3}"#)], 4);
        assert_eq!(out, ["aim 10,20", "scroll(10, 20, down, 3)"]);
    }

    #[test]
    fn watching_never_moves_the_pointer() {
        let list = r#"{"steps":[{"do":"watch","x":0,"y":0,"to_x":10,"to_y":10},{"do":"click","x":10,"y":20}]}"#;
        assert_eq!(read(&[(ACT, list)], 8), ["watch(0, 0 to 10, 10)", "aim 10,20", "click(10, 20)"]);
    }

    #[test]
    fn a_watched_strip_is_an_ephemeral_attachment_before_the_current_screen() {
        let vision = Vision {
            http: client().unwrap(),
            auth: Auth::Key(crate::key::Key::fake("test")),
            provider: Provider::default(),
            quality: 85,
            prompts: Arc::default(),
            case: Case::default(),
            line: None,
            cache: Default::default(),
        };
        let ask = Ask {
            frame: Some(Arc::new(crate::frame::tests::flat(64, 36, 9))),
            size: (64, 36),
            film: Some(Strip { px: vec![1; 64 * 36 * 4], from: (64, 36), size: (64, 36), text: "recent changes".into(), looks: 2 }),
            ..Ask::quick("what flashed?".into(), (false, false))
        };
        assert_eq!(ask.images(), 2);
        let current = Arc::new(EncodedImage {
            jpeg: Arc::new(vec![0xAA]),
            data_url: Arc::from("data:image/jpeg;base64,AA=="),
        });
        let with_picture = Pictures {
            now: Some(current.clone()),
            film: Some(("recent changes".into(), Some("data:image/jpeg;base64,AA==".into()))),
            ..Default::default()
        };
        let body = vision.body(&ask, &with_picture);
        let content = body["input"][0]["content"].as_array().unwrap();
        let at = |kind: &str| content.iter().position(|p| p["type"] == kind).unwrap();
        let film_text = content.iter().position(|p| p["text"] == "recent changes").unwrap();
        let film_image = at("input_image");
        let current_text = content.iter().position(|p| p["text"] == "Screen now, 64x36 pixels:").unwrap();
        assert!(film_text < film_image && film_image < current_text);
        assert_eq!(content.iter().filter(|p| p["type"] == "input_image").count(), 2);
        assert_eq!(content[film_image]["once"], true);
        assert_eq!(content[film_text]["once"], true);
        assert_eq!(content.last().unwrap()["type"], "input_image");
        assert!(content.last().unwrap().get("once").is_none());

        let words_only = Ask { film: Some(Strip { px: vec![], ..ask.film.clone().unwrap() }), ..ask };
        assert_eq!(words_only.images(), 1);
        let body = vision.body(
            &words_only,
            &Pictures {
                now: Some(current),
                film: Some(("nothing came and went".into(), None)),
                ..Default::default()
            },
        );
        let content = body["input"][0]["content"].as_array().unwrap();
        assert_eq!(content.iter().filter(|p| p["type"] == "input_image").count(), 1);
        assert!(content.iter().any(|p| p["text"] == "nothing came and went" && p["once"] == true));
    }

    #[test]
    fn every_step_of_an_answer_comes_through() {
        let click = |x: i32| format!(r#"{{"x":{x},"y":20}}"#);
        let (a, b) = (click(10), click(30));
        let calls = [("click", a.as_str()), ("pause", r#"{"ms":300}"#), ("click", &b), ("type_text", r#"{"text":"收到"}"#), ("task", r#"{"name":"回消息"}"#), ("hotkey", r#"{"keys":"enter"}"#)];
        let steps = ["aim 10,20", "click(10, 20)", "pause(300)", "aim 30,20", "click(30, 20)", "type_text(\"收到\")", "task(\"回消息\")", "hotkey(enter)"];
        assert_eq!(read(&calls, 4), steps);
        // but nothing that comes after waiting for something
        let out = read(&[("click", &a), ("wait", r#"{"for":"screen"}"#), ("click", &b)], 4);
        assert_eq!(out, ["aim 10,20", "click(10, 20)", "wait(Screen)"]);
        assert_eq!(read(&[("look_closer", "{}"), ("click", &a)], 1), ["look_closer"]);
    }

    #[test]
    fn what_cannot_be_read_is_told_and_the_rest_counts() {
        let list = r#"{"steps":[{"do":"click","x":10,"y":20},{"do":"tap","x":30,"y":20},{"do":"click","x":50,"y":20},{"do":"take_note","text":"第一家"}]}"#;
        for n in [1, 4, 500] {
            let out = read_with(Reader::lenient(), &[(ACT, list), ("label", LABEL)], n);
            assert_eq!(out[..4], ["aim 10,20", "click(10, 20)", "? tap", "take_note(\"第一家\")"], "{n} at a time: nowhere to go for something unknown");
        }
        // a step that does not say what it is, a list with nothing in it, a function that does not exist, one with something missing
        assert_eq!(read_with(Reader::lenient(), &[(ACT, r#"{"steps":[{"x":30,"y":20}]}"#)], 3), ["? "]);
        assert_eq!(read_with(Reader::lenient(), &[(ACT, r#"{"steps":[]}"#)], 3).len(), 1);
        assert_eq!(read_with(Reader::lenient(), &[("look_closer", r#"{"x":30,"y":20}"#)], 3), ["? look_closer"]);
        assert_eq!(read_with(Reader::lenient(), &[(ACT, r#"{"steps":[{"do":"press","keys":"enter"},{"do":"wait"}]}"#)], 3), ["hotkey(enter)", "wait(Screen)"]);
        // a mark that cannot be drawn is in nobody's way
        let out = read_with(Reader::lenient(), &[("draw", r#"{"id":"a"}"#), (ACT, r#"{"steps":[{"do":"click","x":10,"y":20}]}"#)], 500);
        assert_eq!(out, ["? draw", "aim 10,20", "click(10, 20)"]);
    }

    #[test]
    fn a_list_of_steps_is_carried_out_while_it_arrives() {
        let list = r#"{"steps":[{"do":"click","x":10,"y":20},{"do":"task","name":"回消息"},{"do":"pause","ms":300},{"do":"click","x":30,"y":20},{"do":"type_text","text":"收到"}]}"#;
        let steps = ["aim 10,20", "click(10, 20)", "task(\"回消息\")", "pause(300)", "aim 30,20", "click(30, 20)", "type_text(\"收到\")"];
        for n in [1, 4, 500] {
            assert_eq!(read(&[(ACT, list)], n), steps, "{n} at a time");
        }
        // with the wait for the next picture the steps are over, but not the notes
        let list = r#"{"steps":[{"do":"click","x":10,"y":20},{"do":"wait"},{"do":"click","x":30,"y":20},{"do":"take_note","text":"第一家 30 元"}]}"#;
        for n in [1, 4, 500] {
            assert_eq!(read(&[(ACT, list)], n), ["aim 10,20", "click(10, 20)", "wait(Screen)", "take_note(\"第一家 30 元\")"], "{n} at a time");
        }
        // and each is counted once, however many pieces it comes in
        let mut r = Reader::default();
        r.feed(&json!({"type": "response.output_item.added", "item": {"type": "function_call", "id": "a", "call_id": "call_a", "name": ACT}}), &mut |_| ()).unwrap();
        for d in list.chars() {
            r.feed(&json!({"type": "response.function_call_arguments.delta", "item_id": "a", "delta": d.to_string()}), &mut |_| ()).unwrap();
        }
        assert_eq!(r.all.iter().map(|a| a.1.as_str()).collect::<Vec<_>>(), ["click", "wait", "click", "take_note"]);
        // the first step is there long before the end
        let (mut r, mut seen) = (Reader::default(), vec![]);
        let mut on = |e: ModelEv| if let ModelEv::Call { action, call } = e { seen.push((action.describe(), call)) };
        r.feed(&json!({"type": "response.output_item.added", "item": {"type": "function_call", "id": "a", "call_id": "call_a", "name": ACT}}), &mut on).unwrap();
        r.feed(&json!({"type": "response.function_call_arguments.delta", "item_id": "a", "delta": r#"{"steps":[{"do":"click","x":10,"y":20}"#}), &mut on).unwrap();
        assert_eq!(seen, [("click(10, 20)".to_string(), "call_a".to_string())]);
        assert_eq!(r.all, [("call_a".to_string(), "click".to_string())]);
        // an empty list is no answer
        let mut r = Reader::default();
        r.feed(&json!({"type": "response.output_item.added", "item": {"type": "function_call", "id": "a", "call_id": "call_a", "name": ACT}}), &mut |_| ()).unwrap();
        r.feed(&json!({"type": "response.function_call_arguments.done", "item_id": "a", "arguments": r#"{"steps":[]}"#}), &mut |_| ()).unwrap();
        assert!(r.useless());
        // marks may follow in the same answer
        let out = read(&[(ACT, r#"{"steps":[{"do":"scroll","x":1,"y":2,"direction":"up","notches":3}]}"#), ("label", LABEL)], 500);
        assert_eq!(out, ["aim 1,2", "scroll(1, 2, up, 3)", "label(\"t1\", 700, 80, \"点这里\")"]);
    }

    #[test]
    fn several_marks_come_in_one_answer_and_grow_as_they_arrive() {
        let line = r#"{"id":"u","shape":"line","text":null,"color":"auto","fill":"auto","stay":"keep","points":[[1,2],[3,4],[5,6]]}"#;
        let out = read(&[("draw", line), ("label", LABEL), ("done", "{}")], 1);
        assert_eq!(
            out,
            [
                "+draw(\"u\", line, (1, 2) (3, 4))",
                "+draw(\"u\", line, (1, 2) (3, 4) (5, 6))",
                "draw(\"u\", line, (1, 2) (3, 4) (5, 6))",
                "+label(\"t1\", 700, 80, \"点\")",
                "+label(\"t1\", 700, 80, \"点这\")",
                "+label(\"t1\", 700, 80, \"点这里\")",
                "label(\"t1\", 700, 80, \"点这里\")",
                "done"
            ],
            "the pointer is not sent to a label"
        );
    }

    #[test]
    fn one_mark_that_cannot_be_read_does_not_spoil_the_others() {
        // no shape: nothing can be drawn; and a label that stops in the middle keeps what has been written
        let cut = LABEL.strip_suffix("里\"}").unwrap();
        let out = read(&[("draw", r#"{"id":"u"}"#), ("label", LABEL), ("label", cut)], 500);
        assert_eq!(out[0], "label(\"t1\", 700, 80, \"点这里\")");
        assert_eq!(out[1..], ["+label(\"t1\", 700, 80, \"点这\")", "label(\"t1\", 700, 80, \"点这\")"]);
        let mut r = Reader::default();
        r.feed(&json!({"type": "response.output_item.added", "item": {"type": "function_call", "id": "a", "name": "draw"}}), &mut |_| ()).unwrap();
        r.feed(&json!({"type": "response.function_call_arguments.done", "item_id": "a", "arguments": "{}"}), &mut |_| ()).unwrap();
        assert!(r.useless(), "an answer of nothing but that has failed");
        // a click without a target is never guessed
        r.feed(&json!({"type": "response.output_item.added", "item": {"type": "function_call", "id": "b", "name": "click"}}), &mut |_| ()).unwrap();
        assert!(r.feed(&json!({"type": "response.function_call_arguments.done", "item_id": "b", "arguments": "{\"x\":5}"}), &mut |_| ()).is_err());
    }

    #[test]
    fn letting_go_is_a_step_without_fields() {
        let list = r#"{"steps":[{"do":"hold","keys":"shift"},{"do":"release"},{"do":"drag","x":1,"y":2,"to_x":3,"to_y":4}]}"#;
        for n in [1, 4, 500] {
            assert_eq!(read(&[(ACT, list)], n), ["hold(shift)", "release", "aim 1,2", "drag(1, 2 -> 3, 4)"], "{n} at a time");
        }
    }

    use crate::chatgpt::tests::{server, signed_in};
    use crate::config::Budget;
    use crate::key::Key;
    use crate::ledger::Ledger;

    #[test]
    fn the_same_frame_reuses_its_encoded_data_url() {
        let cache = EncodedCache::new(2);
        let frame = Arc::new(crate::frame::tests::flat(64, 36, 9));
        let (first, first_stats) = cache.whole(&frame, 85, (64, 36)).unwrap();
        let (second, second_stats) = cache.whole(&frame, 85, (64, 36)).unwrap();

        assert_eq!(first_stats, CacheStats { misses: 1, ..CacheStats::default() });
        assert_eq!(second_stats, CacheStats { hits: 1, ..CacheStats::default() });
        assert!(Arc::ptr_eq(&first, &second));
        assert!(Arc::ptr_eq(&first.jpeg, &second.jpeg));
        assert!(Arc::ptr_eq(&first.data_url, &second.data_url));
        assert!(first.data_url.starts_with("data:image/jpeg;base64,"));
        assert_eq!(cache.stats(), CacheStats { hits: 1, misses: 1, evictions: 0 });
    }

    #[test]
    fn size_quality_and_frame_identity_are_part_of_the_key() {
        let cache = EncodedCache::new(8);
        let frame = Arc::new(crate::frame::tests::flat(64, 36, 9));
        let same_pixels = Arc::new(crate::frame::tests::flat(64, 36, 9));
        let (base, _) = cache.whole(&frame, 85, (64, 36)).unwrap();
        let (smaller, _) = cache.whole(&frame, 85, (32, 18)).unwrap();
        let (better, _) = cache.whole(&frame, 90, (64, 36)).unwrap();
        let (other, _) = cache.whole(&same_pixels, 85, (64, 36)).unwrap();

        assert!(!Arc::ptr_eq(&base, &smaller));
        assert!(!Arc::ptr_eq(&base, &better));
        assert!(!Arc::ptr_eq(&base, &other));
        assert!(base.data_url == other.data_url, "identical pixels still come from separate immutable frames");
        assert_eq!(cache.stats(), CacheStats { hits: 0, misses: 4, evictions: 0 });
    }

    #[test]
    fn view_area_size_and_ring_are_part_of_the_key_but_its_text_is_not() {
        let cache = EncodedCache::new(8);
        let frame = Arc::new(crate::frame::tests::flat(64, 36, 9));
        let view = View { area: [0, 0, 64, 36], size: (64, 36), ring: None, text: "crop".into(), once: true };
        let (base, _) = cache.view(&frame, &view, 85).unwrap();
        let changed_text = View { text: "same crop, other words".into(), once: false, ..view.clone() };
        let (same, same_stats) = cache.view(&frame, &changed_text, 85).unwrap();
        assert!(Arc::ptr_eq(&base, &same));
        assert_eq!(same_stats.hits, 1, "metadata does not change image bytes");

        let changed = [
            View { area: [1, 0, 64, 36], ..view.clone() },
            View { size: (32, 18), ..view.clone() },
            View { ring: Some((16, 18)), ..view.clone() },
        ];
        for crop in changed {
            let (other, stats) = cache.view(&frame, &crop, 85).unwrap();
            assert!(!Arc::ptr_eq(&base, &other));
            assert_eq!(stats.misses, 1);
        }
        assert_eq!(cache.stats(), CacheStats { hits: 1, misses: 4, evictions: 0 });
    }

    #[test]
    fn concurrent_readers_share_the_same_immutable_encoding() {
        let cache = EncodedCache::new(2);
        let frame = Arc::new(crate::frame::tests::flat(64, 36, 9));
        let (encoded, _) = cache.whole(&frame, 85, (64, 36)).unwrap();
        std::thread::scope(|threads| {
            let expected = encoded.clone();
            let readers: Vec<_> = (0..8)
                .map(|_| {
                    let (cache, frame, expected) = (cache.clone(), frame.clone(), expected.clone());
                    threads.spawn(move || {
                        let (got, stats) = cache.whole(&frame, 85, (64, 36)).unwrap();
                        assert!(Arc::ptr_eq(&got, &expected));
                        assert_eq!(stats, CacheStats { hits: 1, ..CacheStats::default() });
                    })
                })
                .collect();
            for reader in readers {
                reader.join().unwrap();
            }
        });
        assert_eq!(cache.stats(), CacheStats { hits: 8, misses: 1, evictions: 0 });
    }

    #[test]
    fn the_cache_is_lru_bounded_and_does_not_keep_frames_alive() {
        let cache = EncodedCache::new(2);
        let frames: Vec<_> = (1..=3).map(|v| Arc::new(crate::frame::tests::flat(64, 36, v))).collect();
        let (first, _) = cache.whole(&frames[0], 85, (64, 36)).unwrap();
        let (_, _) = cache.whole(&frames[1], 85, (64, 36)).unwrap();
        let (again, _) = cache.whole(&frames[0], 85, (64, 36)).unwrap();
        assert!(Arc::ptr_eq(&first, &again), "the first entry was promoted to newest");

        let (_, third_stats) = cache.whole(&frames[2], 85, (64, 36)).unwrap();
        assert_eq!(third_stats.evictions, 1);
        let (_, second_again) = cache.whole(&frames[1], 85, (64, 36)).unwrap();
        assert_eq!(second_again, CacheStats { misses: 1, evictions: 1, ..CacheStats::default() }, "the least recently used entry was evicted");
        assert_eq!(cache.stats(), CacheStats { hits: 1, misses: 4, evictions: 2 });

        let weak = Arc::downgrade(&frames[0]);
        drop(frames);
        drop(first);
        drop(again);
        assert!(weak.upgrade().is_none(), "the cache holds only Weak frame identities");
    }

    #[tokio::test]
    async fn repeated_requests_report_cache_hits_and_misses() {
        let sent = Arc::new(Mutex::new(vec![]));
        let recorded = sent.clone();
        let url = server(move |r| {
            let (_, body) = r.split_once("\r\n\r\n").unwrap();
            recorded.lock().unwrap().push(serde_json::from_str::<Value>(body).unwrap());
            a_click()
        })
        .await;
        let dir = std::env::temp_dir().join(format!("auralis-vision-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let provider = Provider { url, ..Provider::default() };
        let ledger = Ledger::open(&dir.join("costs.jsonl"), Budget::default(), provider.price.clone()).unwrap();
        let vision = Vision {
            http: client().unwrap(),
            auth: Auth::Key(Key::fake("test")),
            provider,
            quality: 85,
            prompts: Arc::default(),
            case: Case::default(),
            line: None,
            cache: EncodedCache::new(2),
        };
        let frame = Arc::new(crate::frame::tests::flat(64, 36, 9));
        let mut usages = vec![];
        for _ in 0..2 {
            let ask = Ask { frame: Some(frame.clone()), size: (64, 36), ..Ask::quick("点一下".into(), (false, false)) };
            let hold = ledger.hold(&vision.provider.model, &vision.provider.tier, 1).unwrap();
            vision
                .ask(ask, hold, |_, e| {
                    if let ModelEv::End { usage, .. } = e {
                        usages.push(usage);
                    }
                })
                .await;
        }
        let sent = std::mem::take(&mut *sent.lock().unwrap());
        let _ = std::fs::remove_dir_all(dir);

        assert_eq!(usages.len(), 2);
        assert_eq!((usages[0]["cache_hits"].as_u64(), usages[0]["cache_misses"].as_u64()), (Some(0), Some(1)));
        assert_eq!((usages[1]["cache_hits"].as_u64(), usages[1]["cache_misses"].as_u64()), (Some(1), Some(0)));
        assert!(sent[0]["input"] == sent[1]["input"], "the second request sends the cached data URL unchanged");
    }

    /// Ask on the plan. `f` plays the server; returns what came out, what was sent, and what it was worth.
    async fn on_plan(name: &str, times: usize, f: impl Fn(usize) -> (u16, String) + Send + Sync + 'static) -> (Vec<String>, Vec<(String, Value)>, f64) {
        let sent = Arc::new(Mutex::new(vec![]));
        let s = sent.clone();
        let url = server(move |r| {
            let (head, body) = r.split_once("\r\n\r\n").unwrap();
            let auth = head.lines().find_map(|l| l.strip_prefix("authorization: ")).unwrap_or("").to_string();
            let mut all = s.lock().unwrap();
            all.push((auth, serde_json::from_str(body).unwrap()));
            f(all.len())
        })
        .await;
        let renew = server(|_| (200, json!({"access_token": "new", "refresh_token": "r2", "token_type": "Bearer", "expires_in": 3600}).to_string())).await;
        let (plan, dir) = signed_in(name, 3600, &renew);
        let provider = Provider { url, ..Provider::default() };
        let ledger = Ledger::open(&dir.join("costs.jsonl"), Budget::default(), provider.price.clone()).unwrap().on_plan(true);
        let vision = Vision { http: client().unwrap(), auth: Auth::Plan(plan), provider, quality: 85, prompts: Arc::default(), case: Case::default(), line: None, cache: Default::default() };
        let mut out = vec![];
        for _ in 0..times {
            let ask = Ask { frame: Some(Arc::new(crate::frame::tests::flat(64, 36, 9))), size: (64, 36), ..Ask::quick("点一下".into(), (false, false)) };
            let hold = ledger.hold(&vision.provider.model, &vision.provider.tier, 1).unwrap();
            vision
                .ask(ask, hold, |_, e| match e {
                    ModelEv::Call { action, .. } => out.push(action.describe()),
                    ModelEv::End { usd, .. } => out.push(format!("end {usd}")),
                    ModelEv::Failed(e) => out.push(format!("failed {e}")),
                    _ => {}
                })
                .await;
        }
        std::fs::remove_dir_all(dir).unwrap();
        let sent = std::mem::take(&mut *sent.lock().unwrap());
        (out, sent, ledger.worth())
    }

    fn a_click() -> (u16, String) {
        let args = r#"{"steps":[{"do":"click","x":10,"y":20}]}"#;
        let all = [
            json!({"type": "response.output_item.added", "item": {"type": "function_call", "id": "f", "call_id": "c", "name": ACT, "namespace": "pc"}}),
            json!({"type": "response.function_call_arguments.done", "item_id": "f", "arguments": args}),
            json!({"type": "response.completed", "response": {"service_tier": "default", "usage": {"input_tokens": 1000, "output_tokens": 0}}}),
        ];
        (200, all.iter().map(|e| format!("event: x\ndata: {e}\n\n")).collect())
    }

    #[tokio::test]
    async fn a_request_on_the_plan_has_the_form_it_takes() {
        let (out, sent, worth) = on_plan("form", 1, |_| a_click()).await;
        assert_eq!(out, ["click(10, 20)", "end 0"]);
        assert!((worth - 0.002).abs() < 1e-9, "1000 tokens at the fast price");
        let (auth, b) = &sent[0];
        assert_eq!((auth.as_str(), &b["store"], &b["stream"], &b["service_tier"]), ("Bearer old", &json!(false), &json!(true), &json!("priority")));
        assert_eq!(b["input"][0]["role"], "user");
        assert_eq!((&b["tools"][0]["type"], b["tools"].as_array().unwrap().len()), (&json!("namespace"), 1));
        assert_eq!(b["tools"][0]["tools"], tools(&Prompts::default(), Case::default()), "the same functions as with a key");
        // what the plan refuses, from OpenAI's list
        let no = ["background", "conversation", "max_output_tokens", "max_tool_calls", "metadata", "previous_response_id", "prompt_cache_retention", "temperature", "top_p", "truncation", "user"];
        assert!(no.iter().all(|k| b.get(k).is_none()));
    }

    #[tokio::test]
    async fn a_refused_tier_and_a_refused_token_are_put_right_once() {
        let (out, sent, _) = on_plan("right", 2, |n| match n {
            1 => (400, json!({"error": {"code": "subscription_sharing_unsupported_capability", "param": "service_tier"}}).to_string()),
            2 => (401, json!({"detail": "no"}).to_string()),
            _ => a_click(),
        })
        .await;
        assert_eq!(out, ["click(10, 20)", "end 0", "click(10, 20)", "end 0"]);
        let seen: Vec<_> = sent.iter().map(|(a, b)| (a.as_str(), b.get("service_tier").is_some())).collect();
        assert_eq!(seen, [("Bearer old", true), ("Bearer old", false), ("Bearer new", false), ("Bearer new", false)], "and it is remembered");
    }

    #[tokio::test]
    async fn when_the_plan_is_used_up_nothing_more_is_sent() {
        let full = json!({"error": {"code": "subscription_sharing_usage_limit_exceeded", "message": "x"}});
        let f = full.clone();
        let (out, sent, _) = on_plan("full", 3, move |_| (429, f.to_string())).await;
        assert!(sent.len() == 1 && out.len() == 3 && out.iter().all(|o| o.contains(crate::chatgpt::USAGE)), "{out:?}");
        // it may also come after the answer has begun
        let (out, sent, _) = on_plan("full-late", 2, move |_| (200, format!("data: {}\n\n", json!({"type": "response.failed", "response": {"usage": null, "error": full["error"]}})))).await;
        assert!(sent.len() == 1 && out.iter().all(|o| o.contains(crate::chatgpt::USAGE)), "{out:?}");
        // a sign-in that is refused again after renewing is not tried for ever
        let (out, sent, _) = on_plan("401", 2, |_| (401, json!({"detail": "no"}).to_string())).await;
        assert!(sent.len() == 2 && out.iter().all(|o| o.contains("login")), "{out:?}");
    }

    /// The conversation goes on over the connection as it does with a key: only the form of the request differs.
    #[tokio::test]
    async fn the_plan_works_over_the_open_connection_too() {
        let (url, mut got) = crate::conversation::tests::stand_in(|_| {
            Some(vec![
                (0, json!({"type": "response.output_item.added", "item": {"type": "function_call", "id": "f", "call_id": "c", "name": ACT, "namespace": "pc"}})),
                (0, json!({"type": "response.function_call_arguments.done", "item_id": "f", "arguments": r#"{"steps":[{"do":"click","x":10,"y":20}]}"#})),
                (0, json!({"type": "response.completed", "response": {"id": "r1", "usage": {"input_tokens": 10, "output_tokens": 1}}})),
            ])
        })
        .await;
        let (plan, dir) = signed_in("line", 3600, "");
        let auth = Auth::Plan(plan.clone());
        let line = Line::new(&url, auth.clone(), crate::log::Log::open(&dir, true).unwrap());
        let conn = crate::conversation::tests::connected(&line).await;
        let ledger = Ledger::open(&dir.join("costs.jsonl"), Budget::default(), Default::default()).unwrap().on_plan(true);
        let vision = Vision { http: client().unwrap(), auth, provider: Provider::default(), quality: 85, prompts: Arc::default(), case: Case::default(), line: Some(line.clone()), cache: Default::default() };
        let (mut from, mut results) = (None, vec![]);
        for _ in 0..2 {
            let link = Link { conn, from: from.take(), results: std::mem::take(&mut results), thinking: false };
            let ask = Ask { frame: Some(Arc::new(crate::frame::tests::flat(64, 36, 9))), size: (64, 36), link: Some(link), ..Ask::quick("点一下".into(), (false, false)) };
            let hold = ledger.hold("gpt-6.1-terra", "fast", 1).unwrap();
            vision
                .ask(ask, hold, |_, e| match e {
                    ModelEv::End { place, .. } => from = place,
                    ModelEv::Failed(e) => panic!("{e}"),
                    _ => {}
                })
                .await;
            results.push(("c".into(), "done".into()));
        }
        let (a, b) = (got.recv().await.unwrap(), got.recv().await.unwrap());
        assert!(a["tools"][0]["type"] == "namespace" && a["service_tier"] == "priority" && a.get("previous_response_id").is_none());
        assert_eq!((&b["previous_response_id"], &b["input"][0]["type"]), (&json!("r1"), &json!("function_call_output")));
        // a token that ends while the connection is open: the connection is given up, and a new one can be made
        assert!(vision.told(&json!({"type": "error", "status": 401, "error": {"code": "x"}})).is_ok() && line.number().is_none() && plan.stopped().is_none());
        drop((vision, line));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_plain_deepseek_retry_forces_no_reasoning_even_when_configured_to_think() {
        let provider = Provider { api: Api::DeepSeek, effort: "low".into(), think: "high".into(), ..Provider::default() };
        let vision = Vision {
            http: client().unwrap(),
            auth: Auth::Key(crate::key::Key::fake("test")),
            provider,
            quality: 85,
            prompts: Arc::default(),
            case: Case::default(),
            line: None,
            cache: Default::default(),
        };
        let ask = Ask {
            frame: Some(Arc::new(crate::frame::tests::flat(64, 36, 9))),
            size: (64, 36),
            think: true,
            ..Ask::quick("look".into(), (false, false))
        };
        let pictures = Pictures::default();
        assert_eq!(vision.body(&ask, &pictures)["reasoning"]["effort"], "high", "the full request keeps its reasoning");
        let plain = Ask { plain: true, ..ask.clone() };
        assert_eq!(vision.body(&plain, &pictures)["reasoning"]["effort"], "none", "the fallback never reasons");
        let plain_quick = Ask { frame: None, plain: true, ..ask };
        assert_eq!(vision.body(&plain_quick, &pictures)["reasoning"]["effort"], "none");
        assert_eq!(Ask::quick(String::new(), (false, false)).images(), 0);
        assert_eq!(plain.images(), 1);
    }
}
