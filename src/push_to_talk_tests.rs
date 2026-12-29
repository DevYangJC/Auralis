//! The user holds a key to talk, or types: what is asked, what waits, and what a provider that remembers nothing gets to read.
use super::*;
use crate::auth::Auth;
use crate::config::{Api, Provider, Transcribe};
use crate::transcriber::{Transcriber, tests as service};
use crate::console_input::Typed;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The same agent without Live. `transcriber`: who writes down what is said.
fn held(name: &str, transcriber: Option<Transcriber>) -> Rig {
    let mut r = rig(name);
    r.a.hearing = Hearing::Held(transcriber.map(Arc::new));
    r.a.task = Task::new(1, true);
    // These tests exercise the model path; instant commands have their own deterministic-path coverage.
    r.a.cfg.model.instant = false;
    r
}

impl Rig {
    fn type_in(&mut self, words: &str) {
        self.a.on(Ev::Typed(Typed::Line(words.into())));
    }

    /// The key goes down, without a microphone. What was said comes with `written`.
    fn press(&mut self) -> u64 {
        self.a.on_talk(false);
        let id = self.a.talk_begins(false, Some(oneshot::channel().0), None);
        self.a.on_tick();
        assert_ne!(self.tag().0, "聆听中", "not before the microphone is open");
        self.a.on(Ev::Audio(AudioEv::Level(0.1)));
        id
    }

    fn written_down(&mut self, id: u64, words: Result<&str, &str>) {
        self.a.on(Ev::Written(id, words.map(String::from).map_err(String::from), None));
    }

    fn whys(&self) -> Vec<&'static str> {
        self.a.flights.values().filter(|f| !f.quick && !f.used).map(|f| f.why).collect()
    }
}

#[tokio::test]
async fn a_typed_line_is_all_for_us_and_complete() {
    let mut r = held("typed", None);
    r.type_in("打开记事本");
    assert_eq!(r.whys(), ["speech"]);
    assert!(r.a.flights.values().any(|f| f.quick), "and the quick look at the words");
    let p = r.log();
    assert!(p.contains("打开记事本\nThat was said completely, ") && !p.contains("Silence since"), "{p}");
    // no more looks because of silence: nothing more is to come
    r.silence(5000);
    assert_eq!(r.whys(), ["speech"]);
    let id = r.flight();
    r.reply(id, Action::OpenApp { name: "记事本".into() });
    r.done(true);
    // the next sentence stands on a line of its own
    r.type_in("再写上你好");
    assert!(r.log().contains("打开记事本\n再写上你好\n"), "{}", r.log());
}

/// The key goes down, the user talks for a while, and lets go: nothing of what is being done waits for that.
#[tokio::test]
async fn the_work_goes_on_while_the_user_talks_and_the_rest_waits_for_the_words() {
    let mut r = held("goes-on", None);
    r.type_in("算一加一");
    let id = r.flight();
    let click = |x: i32| Action::Click { x, y: 100 };
    r.reply(id, click(100));
    r.reply(id, click(200));
    let before = r.a.generation.load(Ordering::Relaxed);
    let talk = r.press();
    r.reply(id, click(300));
    r.hands_done(true);
    r.a.on_tick();
    assert_eq!(r.presses(), ["click(100, 100)", "click(200, 100)"], "the next step is begun while the user talks");
    assert_eq!(r.a.generation.load(Ordering::Relaxed), before);
    assert_eq!(r.tag(), ("聆听中", true));
    assert_eq!(r.a.bar.as_ref().map(|b| b.kind), Some(crate::overlay::BarKind::Listening));
    // the words are there: the second step is finished, the third one is not begun, and what comes later in the answer is too late
    r.written_down(talk, Ok("算一加二"));
    assert_eq!(r.a.generation.load(Ordering::Relaxed), before, "the step at hand is not broken off");
    r.reply(id, click(400));
    r.end(id);
    r.hands_done(true);
    r.a.on_tick();
    assert!(r.presses().is_empty(), "nothing of the old plan");
    assert_eq!(r.whys().len(), 1);
    let p = r.log();
    assert!(p.contains("算一加一\n算一加二") && p.contains("click(200, 100) -> done") && p.contains("click(300, 100) -> not done: the user spoke"), "{p}");
}

#[tokio::test]
async fn questions_are_asked_while_the_user_talks_and_asked_again_with_the_words() {
    let mut r = held("asks", None);
    r.type_in("算一加一");
    let talk = r.press();
    // the answer comes while the user talks, and so does the next question
    let id = r.flight();
    r.reply(id, Action::Click { x: 100, y: 100 });
    r.done(true);
    assert_eq!((r.presses().len(), r.whys()), (1, vec!["next step"]));
    // pressed by mistake: nothing has changed
    r.written_down(talk, Err("没有听到说话"));
    r.a.on_tick();
    assert_eq!(r.whys(), ["next step"]);
    // the words are there before the answer: what is decided without them is not done
    let (old, talk) = (r.flight(), r.press());
    r.written_down(talk, Ok("算一加二"));
    assert_eq!(r.whys(), ["speech"]);
    r.reply(old, Action::Click { x: 200, y: 200 });
    assert!(r.presses().is_empty() && r.flight() > old);
    assert!(r.log().contains("算一加一\n算一加二"));
}

#[tokio::test]
async fn a_task_that_ends_while_the_user_talks_does_not_take_the_words_along() {
    let mut r = held("ends", None);
    r.type_in("打开记事本");
    let talk = r.press();
    let id = r.flight();
    r.reply(id, Action::Done);
    r.end(id);
    assert!(r.a.task.finished.is_some());
    r.a.task.finished = Some(Instant::now() - DONE_CLEAR * 3);
    r.a.on_tick();
    r.written_down(talk, Ok("再写上你好"));
    r.a.on_tick();
    assert_eq!(r.whys(), ["speech"]);
    assert!(r.a.task.finished.is_none() && r.a.task.heard.ends_with("再写上你好"));
}

#[tokio::test]
async fn the_mouse_and_the_stop_button_work_while_the_user_talks() {
    let mut r = held("takes-over", None);
    r.type_in("打开记事本");
    let id = r.flight();
    r.reply(id, Action::OpenApp { name: "记事本".into() });
    let (talk, before) = (r.press(), r.a.generation.load(Ordering::Relaxed));
    r.a.on_guard(GuardEv::Takeover(Touch::Button));
    assert!(r.a.paused.is_some() && r.a.generation.load(Ordering::Relaxed) > before, "the click counts at once");
    r.written_down(talk, Ok("不用打开了，直接写"));
    assert!(r.a.paused.is_none() && r.a.task.heard.ends_with("直接写"));
}

#[tokio::test]
async fn he_can_turn_around_and_stop_by_voice() {
    let mut r = held("turn", None);
    r.type_in("打开记事本");
    let id = r.flight();
    r.reply(id, Action::OpenApp { name: "记事本".into() });
    let before = r.a.generation.load(Ordering::Relaxed);
    let talk = r.press();
    r.written_down(talk, Ok("不对，打开计算器"));
    assert!(r.a.generation.load(Ordering::Relaxed) > before, "the step still running is broken off");
    let step = r.a.acting.as_ref().and_then(|a| a.running).unwrap();
    r.a.on_executed(Outcome { step, kind: Kind::Aborted { typed: 0 }, hurried: false, rested: false, drifted: false, started: None, acted: Instant::now() });
    assert_eq!(r.whys().len(), 1);
    // stop ends everything, and nothing is asked
    let talk = r.press();
    r.written_down(talk, Ok("停！"));
    r.a.on_tick();
    assert!(r.a.task.heard.is_empty() && r.a.flights.is_empty() && r.a.stopped);
    // the next words count again
    r.type_in("打开画图");
    assert_eq!((r.whys(), r.a.stopped), (vec!["speech"], false));
}

#[tokio::test]
async fn esc_twice_forgets_what_is_being_said() {
    let mut r = held("esc", None);
    r.type_in("打开记事本");
    let talk = r.press();
    r.a.on_guard(GuardEv::Stop);
    r.written_down(talk, Ok("打开计算器"));
    r.a.on_tick();
    assert!(r.a.flights.is_empty() && r.a.task.heard.is_empty());
    // the same with the button at the top
    r.type_in("打开记事本");
    let talk = r.press();
    r.a.on_guard(GuardEv::Halt);
    r.written_down(talk, Ok("打开计算器"));
    assert!(r.a.flights.is_empty());
}

#[tokio::test]
async fn sentences_keep_their_order() {
    let mut r = held("order", None);
    let (a, b) = (r.press(), r.press());
    r.written_down(b, Ok("写上你好"));
    assert!(r.a.task.heard.is_empty(), "the first one is still being written down");
    r.type_in("然后保存");
    r.written_down(a, Ok("打开记事本"));
    assert_eq!(r.a.task.heard, "打开记事本\n写上你好\n然后保存");
    r.a.on_tick();
    assert_eq!(r.whys().last(), Some(&"speech"));
}

#[tokio::test]
async fn a_risky_step_waits_for_a_yes() {
    let ask = |r: &mut Rig| {
        r.type_in("把这封信发出去");
        let id = r.flight();
        r.reply(id, Action::AskConfirm { what: "发送邮件".into() });
        assert!(r.a.confirm.is_some());
    };
    let mut r = held("confirm", None);
    ask(&mut r);
    let talk = r.press();
    assert!(r.a.confirm.is_some(), "the question stays while the user talks");
    r.written_down(talk, Ok("确认。"));
    assert!(r.a.confirm.is_none());
    assert_eq!(r.whys(), ["confirmed"]);
    assert!(r.log().contains(CONFIRMED), "{}", r.log());

    let mut r = held("refused", None);
    ask(&mut r);
    r.type_in("不要");
    assert!(r.a.confirm.is_none() && r.whys().is_empty() && r.log().contains("the user refused"));

    // more than a no: it has to be read
    let mut r = held("instead", None);
    ask(&mut r);
    r.type_in("不要发给他，发给小王");
    assert_eq!(r.whys(), ["speech"]);
    assert!(r.log().contains("did not confirm and said something else"));

    // the user was already talking about something else when the question came up: that is no answer to it, whatever they say
    let mut r = held("before", None);
    r.type_in("把这封信发出去");
    let (id, talk) = (r.flight(), r.press());
    r.reply(id, Action::AskConfirm { what: "发送邮件".into() });
    assert!(r.a.confirm.is_some());
    r.written_down(talk, Ok("好的"));
    assert!(r.a.confirm.is_none() && r.whys() == ["speech"] && !r.log().contains(CONFIRMED), "{}", r.log());
    assert!(r.log().contains("saying something else when the question came up"), "{}", r.log());

    // the key does the same as before
    let mut r = held("key", None);
    ask(&mut r);
    r.a.on_guard(GuardEv::Confirm);
    assert_eq!(r.whys(), ["confirmed"]);
}

#[tokio::test]
async fn after_the_user_took_over_any_sentence_goes_on() {
    let mut r = held("takeover", None);
    r.type_in("打开记事本");
    let id = r.flight();
    r.reply(id, Action::OpenApp { name: "记事本".into() });
    r.done(true);
    r.a.on_guard(GuardEv::Takeover(Touch::Button));
    assert!(r.a.paused.is_some());
    // pressed by mistake: the user still has the mouse
    let talk = r.press();
    r.written_down(talk, Err("没有听到说话"));
    r.a.on_tick();
    assert!(r.a.paused.is_some() && !r.whys().contains(&"speech"));
    r.type_in("好，接着写");
    assert!(r.a.paused.is_none());
    assert_eq!(r.whys(), ["speech"]);
}

#[tokio::test]
async fn nothing_is_asked_before_there_is_a_fresh_picture() {
    let mut r = held("picture", None);
    r.a.fresh = Some(Instant::now());
    r.type_in("打开记事本");
    r.a.on_tick();
    assert!(r.a.flights.is_empty(), "the picture is from before");
    r.a.store.push(flat(1920, 1080, 90));
    r.a.on_tick();
    assert_eq!(r.whys(), ["speech"]);
}

/// Nobody watches the screen for us: the first looks come one after another, then only when something has changed and is at rest.
#[tokio::test]
async fn a_slow_screen_is_waited_for_without_anybody_watching() {
    let mut r = held("slow", None);
    r.a.cfg.model.quick = false;
    r.type_in("等它下载完就打开");
    for _ in 0..=WAIT_LOOKS_BLIND {
        assert!(r.a.task.waiting.is_none());
        let id = r.flight();
        r.reply(id, Action::Wait { on: WaitFor::Screen });
        r.end(id);
        if r.a.task.waiting.is_none() {
            let (task, wait) = (r.a.task.id, r.a.screen_wait_seq);
            r.a.on(Ev::ScreenWaited(task, wait));
        }
    }
    assert!(r.a.task.waiting.is_some() && r.whys().is_empty());
    let later = |r: &mut Rig, s: u64| {
        r.a.task.waiting.as_mut().unwrap().0 -= Duration::from_secs(s);
        r.a.on_tick();
    };
    later(&mut r, 6);
    assert!(r.whys().is_empty(), "nothing has changed");
    r.a.store.push(flat(1920, 1080, 90));
    std::thread::sleep(Duration::from_millis(1100));
    later(&mut r, 1);
    assert_eq!(r.whys(), ["screen"], "after five seconds, not after eighty");
}

#[tokio::test]
async fn it_is_told_when_the_user_is_done_and_how_much_it_took() {
    let mut r = held("told", None);
    r.type_in("打开记事本");
    let id = r.flight();
    r.reply(id, Action::Done);
    r.end(id);
    assert!(r.a.task.told && r.a.task.answers == 1 && r.a.task.finished.is_some());
    // thanks end it without a question
    r.type_in("谢谢");
    assert!(r.a.flights.is_empty() && r.a.task.heard.is_empty());
}

/// From the key to the question: a recording stands in for the microphone, and a server on this PC for DeepSeek's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_key_records_until_it_is_let_go() {
    let (url, mut got) = service::stand_in(|n, _| match n {
        0 | 1 => (503, "busy".into()),
        _ => (200, r#"{"request_id":"1","text":"打开记事本。","duration_ms":900}"#.into()),
    })
    .await;
    let mut r = held("record", Some(Transcriber::new(service::to(Api::DeepSeek, &url), Key::fake("k")).unwrap()));
    let file = r.dir.join("speech.wav");
    std::fs::write(&file, crate::transcriber::wav(&service::speech(3.0))).unwrap();
    r.a.opts.source = Source::Wav(file);
    let ms = Duration::from_millis;
    async fn next(r: &mut Rig) {
        let t0 = Instant::now();
        while r.a.listening() {
            assert!(t0.elapsed() < Duration::from_secs(8));
            tokio::time::sleep(Duration::from_millis(10)).await;
            while let Ok(e) = r._ev.try_recv() {
                r.a.on(e);
            }
        }
    }
    r.a.on_guard(GuardEv::Talk(true));
    tokio::time::sleep(ms(700)).await;
    while let Ok(e) = r._ev.try_recv() {
        r.a.on(e);
    }
    assert!(r.a.key_is_down() && r.a.listening_line().contains("录音"));
    r.a.on_guard(GuardEv::Talk(false));
    assert!(!r.a.key_is_down() && r.a.listening());
    next(&mut r).await;
    let first = got.recv().await.unwrap().samples;
    let seconds = first.len() as f64 / crate::audio::RATE as f64;
    assert!((0.7..1.3).contains(&seconds), "as long as the key was held, and a little for the last word: {seconds}");
    assert!(r.a.task.heard.is_empty() && r.a.unwritten.is_some(), "the service failed twice, but nothing is lost");
    // a tap sends the same again
    r.a.opts.source = Source::Wav({
        let f = r.dir.join("silence.wav");
        std::fs::write(&f, crate::transcriber::wav(&vec![0; 24000])).unwrap();
        f
    });
    r.a.on_guard(GuardEv::Talk(true));
    r.a.on_guard(GuardEv::Talk(false));
    next(&mut r).await;
    assert_eq!(got.recv().await.unwrap().samples, first);
    assert_eq!(got.recv().await.unwrap().samples, first);
    assert_eq!((r.a.task.heard.as_str(), r.whys()), ("打开记事本。", vec!["speech"]));
    assert!(r.a.unwritten.is_none());
    // nothing was said and nothing is left: that is no sentence
    r.a.on_guard(GuardEv::Talk(true));
    r.a.on_guard(GuardEv::Talk(false));
    next(&mut r).await;
    assert_eq!(r.a.task.heard, "打开记事本。");
    // a session that was closed is opened by the key, and what is being said goes with it when it is closed again
    r.a.on_guard(GuardEv::Talk(true));
    r.a.on_guard(GuardEv::Toggle);
    assert!(r.a.session.is_none() && !r.a.listening());
}

/// Stands in for DeepSeek: it keeps nothing, and turns down whatever leaves out a part of what came before, as DeepSeek does.
/// `script`: the answers to the questions with a picture; none: the connection breaks.
async fn pretend_deepseek(script: Vec<Vec<(&'static str, Value)>>) -> (String, mpsc::UnboundedReceiver<Value>) {
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", server.local_addr().unwrap());
    let (tx, rx) = mpsc::unbounded_channel();
    let all = Arc::new(std::sync::Mutex::new((VecDeque::from(script), Vec::<Value>::new())));
    tokio::spawn(async move {
        while let Ok((mut s, _)) = server.accept().await {
            let (all, tx) = (all.clone(), tx.clone());
            tokio::spawn(async move {
                let mut b = vec![];
                let (head, body) = loop {
                    if s.read_buf(&mut b).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let Some(at) = b.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                    let head = String::from_utf8_lossy(&b[..at]).to_string();
                    let len = head.to_lowercase().split("content-length:").nth(1).and_then(|l| l.lines().next()?.trim().parse().ok()).unwrap_or(0);
                    if b.len() >= at + 4 + len {
                        break (head, serde_json::from_slice::<Value>(&b[at + 4..]).unwrap_or_default());
                    }
                };
                if !head.starts_with("POST /responses ") {
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await;
                    return;
                }
                // our own answers in the conversation, as they were given
                let given: Vec<Value> = body["input"].as_array().into_iter().flatten().filter(|i| matches!(i["type"].as_str(), Some("reasoning" | "function_call"))).cloned().collect();
                let answer = {
                    let mut all = all.lock().unwrap();
                    assert!(all.1.starts_with(&given), "each part of its answers comes back as it was");
                    match all.0.pop_front() {
                        Some(a) if a.is_empty() => None,
                        a => {
                            let mut events = stream(&a.unwrap_or_else(waits), 30);
                            let n = all.1.len();
                            let calls = events.iter().filter(|e| e.1["type"] == "response.function_call_arguments.done").map(|e| e.1.clone()).collect::<Vec<_>>();
                            let added = events.iter().filter(|e| e.1["type"] == "response.output_item.added").map(|e| e.1["item"].clone());
                            let mut output = vec![json!({"type": "reasoning", "id": format!("rs_{n}"), "content": [{"type": "reasoning_text", "text": "嗯"}]})];
                            output.extend(added.zip(&calls).map(|(mut item, done)| {
                                item["arguments"] = done["arguments"].clone();
                                item
                            }));
                            events.last_mut().unwrap().1["response"]["output"] = json!(output);
                            // a new conversation forgets the old one
                            all.1 = given.into_iter().chain(output).collect();
                            Some(events)
                        }
                    }
                };
                let _ = tx.send(body);
                let Some(events) = answer else { return };
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n").await;
                for (ms, e) in events {
                    tokio::time::sleep(Duration::from_millis(ms.min(30))).await;
                    if s.write_all(format!("event: x\ndata: {e}\n\n").as_bytes()).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (url, rx)
}

/// Every call has its result, and right after the answer it belongs to.
fn complete(q: &Value) {
    let input = q["input"].as_array().unwrap();
    for (i, c) in input.iter().enumerate().filter(|(_, c)| c["type"] == "function_call") {
        let there = input[i..].iter().filter(|o| o["type"] == "function_call_output" && o["call_id"] == c["call_id"]).count();
        assert_eq!(there, 1, "{}", c["call_id"]);
    }
}

fn deepseek(r: &mut Rig, url: String) {
    let file = r.dir.join("settings.toml");
    std::fs::write(&file, "[model]\nprovider = \"deepseek\"\nquick = false").unwrap();
    let cfg = Config::load(&file, None, None).unwrap();
    let provider = Provider { url: url.clone(), ..cfg.provider.clone() };
    let line = crate::conversation::Line::telling_all(&provider.at("responses"), Auth::Key(Key::fake("test")), r.a.log.clone(), crate::vision::client().unwrap());
    let old = r.a.vision.clone();
    let case = Case { small: false, parts: true, whole: true, ..old.case };
    r.a.vision = Arc::new(Vision { http: old.http.clone(), auth: Auth::Key(Key::fake("test")), provider: provider.clone(), quality: 85, prompts: Arc::new(crate::prompts::Prompts::of(Api::DeepSeek)), case, line: Some(line), cache: Default::default() });
    r.a.cfg = cfg;
    // The scripted provider expects one request at a time; image encoding in an unoptimized test build can otherwise outlast the hedge delay.
    r.a.cfg.model.hedge_ms = 60_000;
    r.a.cfg.provider = provider;
    r.a.cfg.provider.twice = false;
    r.a.cfg.provider.plain_after_ms = 0;
}

fn latency(name: &str) -> Rig {
    let mut r = held(name, None);
    deepseek(&mut r, "http://127.0.0.1:9/".into());
    r
}

#[tokio::test]
async fn deepseek_twins_send_at_once_and_the_first_valid_action_wins() {
    let mut r = latency("latency-twins");
    r.a.cfg.provider.twice = true;
    r.a.cfg.model.hedge_ms = 1;
    r.type_in("点这个");

    let mut ids: Vec<_> = r.a.flights.iter().filter(|(_, f)| !f.quick).map(|(&id, _)| id).collect();
    ids.sort_unstable();
    assert_eq!(ids.len(), 2, "both copies are sent immediately");
    let race = r.a.flights[&ids[0]].race.expect("a race group");
    assert!(ids.iter().all(|id| r.a.flights[id].race == Some(race) && r.a.flights[id].hedged && !r.a.flights[id].plain));
    std::thread::sleep(Duration::from_millis(20));
    r.a.on_tick();
    assert_eq!(r.a.flights.values().filter(|f| !f.quick).count(), 2, "the delayed hedge must not send a third copy");

    let (winner, loser) = (ids[0], ids[1]);
    r.reply(winner, Action::Click { x: 100, y: 100 });
    r.reply(loser, Action::Click { x: 500, y: 500 });
    assert_eq!(r.presses(), ["click(100, 100)"]);
    assert_eq!(r.a.flights.values().filter(|f| !f.quick).count(), 1);
    assert!(r.a.flights.contains_key(&winner) && !r.a.flights.contains_key(&loser));
    assert_eq!(r.a.acting.as_ref().map(|a| a.flight), Some(winner));
    assert_eq!(r.a.task.trouble, 0);

    r.end(winner);
    tokio::task::yield_now().await;
    assert!(r.a.ledger.model() > 0.0, "both holds are accounted for, including the cancelled twin");
}

#[tokio::test]
async fn one_failed_twin_stays_quiet_and_two_failures_retry_once() {
    let mut r = latency("latency-twin-failures");
    r.a.cfg.provider.twice = true;
    r.type_in("点这个");
    let mut ids: Vec<_> = r.a.flights.iter().filter(|(_, f)| !f.quick).map(|(&id, _)| id).collect();
    ids.sort_unstable();
    assert_eq!(ids.len(), 2);

    r.a.on_model(ids[0], (1920, 1080), ModelEv::Failed("connection lost".into()));
    let log = r.written();
    assert_eq!(log.matches("\"twin_failed\"").count(), 1);
    assert_eq!(log.matches("\"ask_failed\"").count(), 0);
    assert_eq!(r.a.task.trouble, 0);
    assert_eq!(r.a.flights.iter().filter(|(_, f)| !f.quick).count(), 1);

    r.a.on_model(ids[1], (1920, 1080), ModelEv::Failed("connection lost".into()));
    let log = r.written();
    assert_eq!(log.matches("\"twin_failed\"").count(), 1, "only the first failure is silent");
    assert_eq!(log.matches("\"ask_failed\"").count(), 1, "the user sees one failure for the pair");
    assert_eq!(r.a.task.trouble, 1);
    let retried: Vec<_> = r.a.flights.iter().filter(|(_, f)| !f.quick).map(|(&id, _)| id).collect();
    assert_eq!(retried.len(), 2, "one retried pair, not two retries");
    assert!(retried.iter().all(|id| !ids.contains(id)));
    assert!(retried.iter().all(|id| r.a.flights[id].race == r.a.flights[&retried[0]].race));
}

#[tokio::test]
async fn an_empty_twin_end_is_silent_until_the_last_copy_ends() {
    let mut r = latency("latency-twin-empty");
    r.a.cfg.provider.twice = true;
    r.type_in("点这个");
    let mut ids: Vec<_> = r.a.flights.iter().filter(|(_, f)| !f.quick).map(|(&id, _)| id).collect();
    ids.sort_unstable();
    assert_eq!(ids.len(), 2);

    r.end(ids[0]);
    assert_eq!(r.written().matches("\"twin_ended\"").count(), 1);
    assert_eq!(r.a.task.trouble, 0);
    assert_eq!(r.a.flights.values().filter(|f| !f.quick).count(), 1, "the other copy may still answer");
    r.end(ids[1]);
    assert_eq!(r.a.task.trouble, 1);
    let retried: Vec<_> = r.a.flights.iter().filter(|(_, f)| !f.quick).map(|(&id, _)| id).collect();
    assert_eq!(retried.len(), 2, "the pair triggers one retry");
    assert!(retried.iter().all(|id| !ids.contains(id)));
}

#[tokio::test]
async fn a_twin_pair_shares_one_safe_plain_retry() {
    let mut r = latency("latency-twins-plain");
    r.a.cfg.provider.twice = true;
    r.a.cfg.provider.plain_after_ms = 40;
    r.a.cfg.model.hedge_ms = 1;
    r.type_in("点这个");
    let ids: Vec<_> = r.a.flights.iter().filter(|(_, f)| !f.quick).map(|(&id, _)| id).collect();
    assert_eq!(ids.len(), 2, "the pair starts together");

    std::thread::sleep(Duration::from_millis(70));
    r.a.on_tick();
    let all: Vec<_> = r.a.flights.iter().filter(|(_, f)| !f.quick).map(|(&id, f)| (id, f)).collect();
    assert_eq!(all.len(), 3, "one pair plus one shared fallback");
    let plain: Vec<_> = all.iter().filter(|(_, f)| f.plain).map(|(id, _)| *id).collect();
    assert_eq!(plain.len(), 1);
    let race = r.a.flights[&plain[0]].race.expect("shared race group");
    assert!(all.iter().all(|(_, f)| f.race == Some(race) && f.ask.is_none()));

    r.reply(plain[0], Action::Click { x: 100, y: 100 });
    assert_eq!(r.presses(), ["click(100, 100)"]);
    assert!(ids.iter().all(|id| !r.a.flights.contains_key(id)), "the safe fallback cancels both slower copies");
    assert!(r.a.flights.contains_key(&plain[0]));
}

/// One request that has produced nothing for too long, and its single plain retry: (first, second).
fn plainly(r: &mut Rig, words: &str) -> (u64, u64) {
    r.a.cfg.provider.twice = false;
    r.a.cfg.provider.plain_after_ms = 40;
    r.a.cfg.model.hedge_ms = 1;
    r.type_in(words);
    let first = r.flight();
    let original_ask = r.a.flights[&first].ask.clone().expect("the original question can be retried");
    let original_basis = r.a.flights[&first].basis.clone();
    r.a.on_tick();
    assert_eq!(r.a.flights.values().filter(|f| !f.quick).count(), 1, "the retry waits for the delay");
    std::thread::sleep(Duration::from_millis(70));
    r.a.on_model(first, (1920, 1080), ModelEv::Alive);
    r.a.on_tick();
    let second = r.flight();
    assert!(second > first && r.a.flights[&second].plain && !r.a.flights[&first].plain);
    assert_eq!(r.a.flights[&second].race, r.a.flights[&first].race);
    assert!(r.a.flights[&first].ask.is_none(), "the plain retry is sent only once");
    assert_eq!(r.a.flights.values().filter(|f| !f.quick).count(), 2, "the legacy hedge must not add a third copy");
    let plain_basis = &r.a.flights[&second].basis;
    assert!(Arc::ptr_eq(&original_ask.frame.as_ref().unwrap(), &plain_basis.frame));
    assert!(Arc::ptr_eq(&original_basis.frame, &plain_basis.frame));
    assert_eq!(original_basis.uia.as_ref().map(Arc::as_ptr), plain_basis.uia.as_ref().map(Arc::as_ptr));
    assert!(r.written().contains("\"ev\":\"plain\""));
    (first, second)
}

#[tokio::test]
async fn a_slow_request_gets_a_plain_retry_and_its_safe_action_wins() {
    let mut r = latency("latency-plain-click");
    let (first, second) = plainly(&mut r, "点这个");
    r.reply(second, Action::Click { x: 100, y: 100 });
    assert_eq!(r.presses(), ["click(100, 100)"]);
    assert!(!r.a.flights.contains_key(&first), "the slower original is cancelled");
    assert!(r.a.flights.contains_key(&second));
}

#[tokio::test]
async fn a_plain_retry_may_point_out_at_once() {
    let mut r = latency("latency-plain-mark");
    let (first, second) = plainly(&mut r, "第三行在哪");
    let label = Action::Label { id: "l1".into(), x: 300, y: 200, with: None, look: Look::default(), stay: Stay::Long, text: "第三行".into() };
    r.a.on_model(second, (1920, 1080), ModelEv::Growing { action: label.clone() });
    assert!(!r.a.flights.contains_key(&first), "a safe growing mark cancels the slower full request");
    assert_eq!(r.a.acting.as_ref().map(|a| a.flight), Some(second));
    r.reply(second, label);
    assert!(!r.a.flights.contains_key(&first));
    assert!(r.a.task.steps.iter().any(|s| s.text.starts_with("label")));
}

#[tokio::test]
async fn a_plain_retry_may_type_into_a_uia_element_with_the_same_snapshot() {
    let mut r = latency("latency-plain-uia");
    let frame = r.a.picture().expect("a picture");
    let sent = r.a.vision.size(&frame, false);
    let mut table = (*super::bound_uia(0)).clone();
    table.sent = sent;
    let table = Arc::new(table);
    r.a.forced_uia = Some(table.clone());
    let (first, second) = plainly(&mut r, "在消息框里输入 hello");
    assert!(Arc::ptr_eq(r.a.flights[&first].basis.uia.as_ref().unwrap(), &table));
    r.reply(second, Action::TypeElement { id: 2, text: "hello".into() });
    let job = r.jobs.try_recv().expect("the element action is dispatched");
    let Job::Do { action, basis, .. } = job else { panic!("a normal executor job") };
    assert_eq!(action, Action::TypeElement { id: 2, text: "hello".into() });
    assert!(Arc::ptr_eq(basis.uia.as_ref().unwrap(), &table), "the safe retry inherited the exact snapshot");
    assert!(!r.a.flights.contains_key(&first));
}

#[tokio::test]
async fn a_plain_retry_cannot_finish_or_redirect_while_the_original_is_still_thinking() {
    let says = |text: &str| Action::Reply { near: None, look: Look::default(), stay: Stay::Long, text: text.into(), finished: true };
    for (n, what) in [
        Action::Done,
        Action::Wait { on: WaitFor::User },
        Action::AskConfirm { what: "ok?".into() },
        Action::SwitchDisplay { screen: 2 },
        Action::LookBack { pages: vec![1] },
        Action::LookCloser { part: None },
        Action::Task { name: Some("changed task".into()) },
        Action::TakeNote { text: "三十".into() },
        Action::Pause { ms: 300 },
        Action::Erase { id: "l1".into(), only: true },
        says("大约三十"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut r = latency(&format!("latency-plain-unsafe-{n}"));
        let (first, second) = plainly(&mut r, "算一下");
        r.reply(second, what.clone());
        r.end(second);
        assert!(r.a.task.finished.is_none() && r.a.task.steps.is_empty(), "{what:?}");
        assert!(r.a.name.is_none() && r.a.confirm.is_none() && r.a.look.is_none(), "{what:?}");
        assert!(r.a.acting.is_none() && r.jobs.try_recv().is_err(), "{what:?}");
        assert!(r.a.flights.contains_key(&first) && !r.a.flights.contains_key(&second), "{what:?}");
        assert!(r.written().contains("\"plain_ignored\""), "{what:?}");
        std::thread::sleep(Duration::from_millis(70));
        r.a.on_tick();
        assert_eq!(r.a.flights.values().filter(|f| !f.quick).count(), 1, "the plain retry must not come again");

        r.reply(first, Action::Click { x: 500, y: 500 });
        assert_eq!(r.presses(), ["click(500, 500)"], "the thinking request still has the say");
    }
}

#[tokio::test]
async fn a_plain_failure_leaves_the_full_request_alone() {
    let mut r = latency("latency-plain-failed");
    let (first, second) = plainly(&mut r, "点这个");
    r.a.on_model(second, (1920, 1080), ModelEv::Failed("fallback failed".into()));
    assert!(r.a.flights.contains_key(&first));
    assert!(!r.a.flights.contains_key(&second));
    assert_eq!(r.a.task.trouble, 0);
    assert!(!r.written().contains("\"ask_failed\"") && r.written().contains("\"plain_failed\""));
    r.reply(first, Action::Click { x: 100, y: 100 });
    assert_eq!(r.presses(), ["click(100, 100)"]);
}

#[tokio::test]
async fn when_the_thinking_request_fails_the_plain_answer_still_cannot_finish() {
    let mut r = latency("latency-plain-after-failure");
    let (first, second) = plainly(&mut r, "点这个");
    r.a.on_model(first, (1920, 1080), ModelEv::Failed("connection lost".into()));
    assert!(r.a.flights.contains_key(&second));
    r.reply(second, Action::Done);
    r.end(second);
    assert!(r.a.task.finished.is_none());
    assert!(!r.a.flights.contains_key(&second));
    let retry = r.flight();
    assert_ne!(retry, first);
    assert_ne!(retry, second);
    assert_eq!(r.a.task.trouble, 1, "the ordinary retry path takes over once the fallback has ended");
}

#[tokio::test]
async fn when_thinking_answers_first_the_plain_retry_is_dropped() {
    let mut r = latency("latency-plain-late");
    let (first, second) = plainly(&mut r, "点这个");
    r.reply(second, Action::Done);
    assert!(r.written().contains("\"plain_ignored\""));
    r.reply(first, Action::Click { x: 100, y: 100 });
    assert!(!r.a.flights.contains_key(&second));
    assert!(r.a.task.finished.is_none());
    assert_eq!(r.presses(), ["click(100, 100)"]);
}

#[tokio::test]
async fn zero_disables_the_plain_retry() {
    let mut r = latency("latency-plain-zero");
    r.a.cfg.provider.plain_after_ms = 0;
    r.type_in("点这个");
    let first = r.flight();
    std::thread::sleep(Duration::from_millis(70));
    r.a.on_tick();
    assert_eq!(r.a.flights.values().filter(|f| !f.quick).count(), 1);
    assert!(r.a.flights.contains_key(&first));
}

/// Where a click on the picture that DeepSeek gets lands on a screen of 1920x1080.
fn there(x: i32, y: i32) -> String {
    let (x, y) = crate::frame::to_native(x, y, (1722, 966), (1920, 1080));
    format!("click({x}, {y})")
}

fn all(asked: &mut mpsc::UnboundedReceiver<Value>) -> Vec<Value> {
    std::iter::from_fn(|| asked.try_recv().ok()).inspect(|q| {
        complete(q);
        assert!(!q.to_string().contains("\"once\""), "that is for us alone");
    }).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_nobody_knows_is_given_back_with_the_right_way_to_write_it() {
    let mut r = held("misread", None);
    let click = |x: i32| ("click", json!({"x": x, "y": 100}));
    let (url, mut asked) = pretend_deepseek(vec![
        vec![click(100), ("tap", json!({"x": 200, "y": 100})), ("release", json!({}))],
        // this one is clear enough
        vec![("press", json!({"keys": "enter"})), click(400)],
        // nothing in these that could be done
        vec![("ctrl+click", json!({"x": 1, "y": 1}))],
        vec![("scroll", json!({"x": 1, "y": 1}))],
        vec![("done", json!({}))],
    ])
    .await;
    deepseek(&mut r, url);
    r.type_in("点一下左边");
    let did = r.until("the end", |r| r.a.task.finished.is_some()).await;
    assert_eq!(did, [there(100, 100), "hotkey(enter)".into(), there(400, 100)], "what was clear is done, what came after the unknown one is not");
    let all = all(&mut asked);
    assert_eq!(all.len(), 5);
    let told = |q: &Value| outputs(q).last().unwrap().to_string();
    let (a, b, c) = (told(&all[1]), told(&all[3]), told(&all[4]));
    assert!(a.starts_with("click -> done; tap -> not carried out: the program cannot read it: {") && a.contains("\"x\":200"), "{a}");
    assert!(a.contains("there is no such step") && a.contains(r#"{"do":"click","x":700,"y":80}"#) && a.ends_with("the last 1: not carried out: it came after what could not be read"), "{a}");
    assert!(b.contains("ctrl+click") && b.contains("hold, click, release"), "{b}");
    assert!(c.contains("missing or of the wrong kind") && c.contains(r#""direction":"#) && !c.contains("double_click"), "only the way to write this one: {c}");
    r.until("its last bytes", |r| r.a.flights.is_empty()).await;
    assert!(r.written().contains("\"misread\"") && r.a.task.trouble == 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_part_of_the_screen_is_enlarged_when_it_asks_for_it() {
    let mut r = held("closer", None);
    let part = ("look_closer", json!({"x": 100, "y": 100, "to_x": 500, "to_y": 400}));
    let click = |x: i32| ("click", json!({"x": x, "y": 100}));
    let (url, mut asked) = pretend_deepseek(vec![vec![part.clone()], vec![click(100), part], vec![click(200)], vec![("done", json!({}))]]).await;
    deepseek(&mut r, url);
    r.type_in("点一下小格子");
    assert_eq!(r.until("the end", |r| r.a.task.finished.is_some()).await, [there(100, 100), there(200, 100)]);
    let all = all(&mut asked);
    // the whole screen each time, and the part after each of the two times it was asked for; the oldest parts fall out of the
    // four-screen stateless history window
    assert_eq!(all.iter().map(pictures).collect::<Vec<_>>(), [1, 3, 4, 4]);
    let news = |q: &Value| q["input"].as_array().unwrap().last().unwrap()["content"].as_array().unwrap().iter().filter_map(|c| c["text"].as_str().map(String::from)).collect::<Vec<_>>();
    let t = news(&all[1]);
    let (at, whole) = (t.iter().position(|t| t.contains("you wanted to see")).unwrap(), t.iter().position(|t| t.starts_with("Screen now, 1722x966")).unwrap());
    assert!(at < whole && whole == t.len() - 1, "the picture to press on comes last: {t:?}");
    assert!(t[at].contains("(100, 100) to (500, 400) of the whole screen below"), "{}", t[at]);
    assert!(!news(&all[3]).iter().any(|t| t.contains("you wanted to see")), "only once");
    assert_eq!(outputs(&all[1]).last().unwrap(), &"done, that part comes enlarged with the next screenshot");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_place_it_pressed_is_shown_if_nothing_changed() {
    let mut r = held("place", None);
    let click = |x: i32| ("click", json!({"x": x, "y": 100}));
    let (url, mut asked) = pretend_deepseek(vec![vec![click(100)], vec![click(200)], vec![("done", json!({}))]]).await;
    deepseek(&mut r, url);
    r.type_in("点一下小格子");
    r.until_with("the end", |r| r.a.task.finished.is_some(), |step| step != there(100, 100)).await;
    let seen = all(&mut asked);
    assert_eq!(seen.iter().map(pictures).collect::<Vec<_>>(), [1, 3, 3], "it is not told again");
    let said = texts(&seen[1]);
    assert!(said.contains("the very point you pressed, (100, 100)"), "{said}");
    assert!(!["missed", "did not hit", "press again", "nothing happened"].iter().any(|w| said.contains(w)), "whether it worked is not for us to say");
    assert!(!texts(&seen[2]).contains("the very point"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_halves_go_along_if_wanted() {
    let mut r = held("halves", None);
    r.a.store.push(flat(2560, 1440, 90));
    let (url, mut asked) = pretend_deepseek(vec![vec![("click", json!({"x": 100, "y": 100}))], vec![("done", json!({}))]]).await;
    deepseek(&mut r, url);
    assert!(!r.a.cfg.provider.halves);
    r.a.cfg.provider.halves = true;
    r.type_in("点一下小格子");
    r.until("the end", |r| r.a.task.finished.is_some()).await;
    let seen = all(&mut asked);
    assert_eq!(seen.iter().map(pictures).collect::<Vec<_>>(), [3, 4], "the old ones are not sent again");
    assert!(texts(&seen[0]).contains("The left part of the same screen") && texts(&seen[0]).contains("The right part"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_api_that_remembers_nothing_is_told_everything() {
    let mut r = held("deepseek", None);
    let click = |x: i32| ("click", json!({"x": x, "y": 100}));
    let (url, mut asked) = pretend_deepseek(vec![vec![click(100), click(200)], vec![click(300)], vec![], vec![click(400)], vec![("done", json!({}))]]).await;
    deepseek(&mut r, url);
    r.type_in("点一下左边");
    let did = r.until("the end", |r| r.a.task.finished.is_some()).await;
    assert_eq!(did, [100, 200, 300, 400].map(|x| there(x, 100)));
    let mut all = vec![];
    while let Ok(q) = asked.try_recv() {
        all.push(q);
    }
    let [first, second, broken, again, last] = all.as_slice() else { panic!("{} questions", all.len()) };
    assert_eq!((&first["model"], &first["reasoning"], &first["tool_choice"]), (&json!("deepseek-flash"), &json!({"effort": "none"}), &json!("required")));
    assert!(["store", "service_tier", "previous_response_id", "parallel_tool_calls"].iter().all(|k| first.get(k).is_none()), "only what it knows");
    assert!(!first.to_string().contains("configuration_update"));
    assert!(texts(first).contains("点一下左边\nThat was said completely"));
    assert!(first["instructions"].as_str().unwrap().contains("按住一个键说完"), "the words for whole sentences");
    // the second question: the first one, all of the answer, what became of it, and the news
    let (a, b) = (first["input"].as_array().unwrap(), second["input"].as_array().unwrap());
    assert_eq!(&b[..a.len()], &a[..]);
    let kinds = |v: &[Value]| v.iter().map(|i| i["type"].as_str().or(i["role"].as_str()).unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(kinds(&b[a.len()..])[..3], ["reasoning", "function_call", "function_call_output"], "{:?}", kinds(b));
    assert_eq!((pictures(first), pictures(second)), (1, 2));
    all.iter().for_each(complete);
    // A transient connection failure must not throw away what DeepSeek was already told locally.
    assert_eq!(pictures(broken), 3);
    assert_eq!(pictures(again), 3);
    assert!(texts(again).contains("点一下左边"), "{}", texts(again));
    let kept_results = again["input"].as_array().unwrap().iter().filter(|i| i["type"] == "function_call_output").filter_map(|i| i["output"].as_str()).collect::<Vec<_>>();
    assert!(kept_results.contains(&"done"), "the successful steps stay in the structured history: {kept_results:?}");
    assert_eq!(pictures(last), 4);
    let log = r.written();
    assert!(log.contains("\"ask_failed\"") && !log.contains("\"anew\"") && r.a.ledger.model() > 0.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_conversation_is_shortened() {
    let mut r = held("shorten", None);
    let (url, mut asked) = pretend_deepseek((0..5).map(|i| vec![("click", json!({"x": 100 + i, "y": 100}))]).chain([vec![("done", json!({}))]]).collect()).await;
    deepseek(&mut r, url);
    r.a.cfg.provider.keep_tokens = 5000;
    r.type_in("点五下");
    r.until("the end", |r| r.a.task.finished.is_some()).await;
    r.until("the last usage report", |r| r.a.flights.is_empty()).await;
    let mut seen = vec![];
    while let Ok(q) = asked.try_recv() {
        seen.push(pictures(&q));
    }
    assert_eq!(seen, [1, 2, 3, 4, 4, 4], "old screenshots leave, while the recent visual window stays bounded");
    let answered: Vec<Value> = r
        .written()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["ev"] == "answered")
        .collect();
    let hits: u64 = answered.iter().filter_map(|event| event["usage"]["cache_hits"].as_u64()).sum();
    let misses: u64 = answered.iter().filter_map(|event| event["usage"]["cache_misses"].as_u64()).sum();
    let encoded_ms: Vec<_> = answered.iter().filter_map(|event| event["usage"]["encoded_ms"].as_u64()).collect();
    println!("six-frame encoding: {encoded_ms:?} ms; hits={hits}, misses={misses}");
    assert_eq!((answered.len(), hits, misses), (6, 5, 1), "the same immutable screen is encoded once and reused");
    let log = r.written();
    assert!(log.contains("\"context_compacted\"") && !log.contains("\"anew\""), "DeepSeek compacts images without resetting the task");
}

/// Whoever chooses DeepSeek needs neither a key nor an address of OpenAI.
#[test]
fn deepseek_alone_is_enough() {
    let dir = std::env::temp_dir().join(format!("auralis-alone-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("s.toml"), include_str!("../defaults/settings.toml")).unwrap();
    let c = Config::load(&dir.join("s.toml"), Some("deepseek"), None).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let Transcribe { url, key_env, api, .. } = c.transcriber().unwrap();
    assert!(c.duplex().is_none() && api == Api::DeepSeek);
    assert_eq!((c.provider.key_env.as_str(), key_env.as_str()), ("DEEPSEEK_API_KEY", "DEEPSEEK_API_KEY"));
    assert!([&c.provider.url, &url].iter().all(|u| u.starts_with("https://api.deepseek.com")));
}
