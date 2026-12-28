// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::mpsc::channel;
use std::thread::JoinHandle;

use serde_json::json;
use tempfile::TempDir;
use usrdeck_core::action::FieldKind;
use usrdeck_core::draw::{Drawing, Shape};
use usrdeck_core::ipc::Outcome;
use usrdeck_core::sky::{Amount, Kind};
use usrdeck_core::units::{Distance, Rain, Temperature, Wind};

use super::*;
use crate::report::tests::answer;

const WAIT: Duration = Duration::from_secs(10);
/// Long enough for a request that should not come.
const QUIET: Duration = Duration::from_millis(250);
const BERLIN: &str = "52.52 13.41 Berlin";

struct Request {
    path: String,
    agent: String,
}

/// Answers the first requests with these numbers and all others with 200.
fn server(refusals: Vec<u16>) -> (String, Receiver<Request>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (sender, requests) = channel();
    std::thread::spawn(move || {
        let mut refusals = refusals.into_iter();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let head: Vec<String> = lines
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .collect();
            let Some(first) = head.first() else {
                continue;
            };
            let path = first.split(' ').nth(1).unwrap().to_string();
            let agent = head.iter().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("user-agent")
                    .then(|| value.trim().to_string())
            });
            let body = if path.contains("/v1/search") {
                json!({"results": [
                    {"name": "Berlin", "latitude": 52.52437, "longitude": 13.41053,
                        "admin1": "Land Berlin", "country": "Germany"},
                    {"name": "Berlin", "latitude": 39.79123, "longitude": -74.92905,
                        "admin1": "New Jersey", "country": "United States"},
                ]})
            } else {
                let mut answer = answer(clock());
                if path.contains("latitude=-33.87") {
                    answer["current"]["weather_code"] = json!(63);
                }
                answer
            };
            let _ = sender.send(Request {
                path,
                agent: agent.unwrap_or_default(),
            });
            let (status, body) = match refusals.next().unwrap_or(200) {
                200 => (200, body),
                status => (status, json!({"error": true, "reason": "52.52 is secret"})),
            };
            let body = body.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (address, requests)
}

fn quick() -> Pace {
    Pace {
        every: 900,
        again: [1, 1, 1000, 1000],
        busy: 1000,
        address: Duration::from_millis(80),
        back: Duration::from_millis(100),
    }
}

struct Stage {
    events: Sender<Event<Own>>,
    inbox: Receiver<(String, FromProvider)>,
    thread: Option<JoinHandle<()>>,
    /// Everything that it said, to look for places in it.
    said: Vec<FromProvider>,
}

impl Stage {
    fn new(server: &str, folder: &Path, place: &str) -> Self {
        let (outbox, inbox) = channel();
        let (events, own_inbox) = channel();
        let (own, file) = (events.clone(), folder.join("weather.json"));
        let thread = std::thread::spawn(move || {
            Engine::new(Out::new(crate::NAME, outbox), own, file, quick()).run(own_inbox);
        });
        let mut stage = Self {
            events,
            inbox,
            thread: Some(thread),
            said: Vec::new(),
        };
        // The same on every computer.
        stage.send(ToProvider::Units(Units {
            temperature: Temperature::Celsius,
            distance: Distance::Km,
            wind: Wind::Kmh,
            rain: Rain::Mm,
            ..Units::default()
        }));
        stage.options(server, json!({"place": place}));
        stage
    }

    fn send(&self, message: ToProvider) {
        self.events.send(Event::Host(Box::new(message))).unwrap();
    }

    fn options(&mut self, server: &str, more: Value) {
        let mut values = json!({"server": server, "search_server": server});
        values
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let values = values.as_object().unwrap().clone();
        self.send(ToProvider::Options { values });
    }

    fn show(&self, item: &str, settings: Value) {
        self.send(ToProvider::Show {
            item: item.into(),
            action: view::ACTION.into(),
            settings,
            place: action::Place::Strip,
            position: 0,
            width: 400,
            height: 100,
            look: Look::default(),
        });
    }

    fn set(&self, item: &str, settings: Value) {
        let item = item.into();
        self.send(ToProvider::Settings { item, settings });
    }

    fn until<T>(&mut self, what: &str, mut find: impl FnMut(&FromProvider) -> Option<T>) -> T {
        let end = Instant::now() + WAIT;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let Ok((_, message)) = self.inbox.recv_timeout(left) else {
                panic!("no {what}");
            };
            let found = find(&message);
            self.said.push(message);
            if let Some(found) = found {
                return found;
            }
        }
    }

    /// Waits for a picture with this text.
    fn reads(&mut self, item: &str, wanted: &str) {
        self.until(wanted, |message| match message {
            FromProvider::Draw { item: own, drawing } if own == item => texts(drawing)
                .iter()
                .any(|text| text.contains(wanted))
                .then_some(()),
            _ => None,
        });
    }

    fn look_up(&mut self, id: u64, text: &str, known: &[&str]) -> Found {
        self.send(ToProvider::LookUp {
            id,
            action: view::ACTION.into(),
            key: "place".into(),
            text: text.into(),
            known: known.iter().map(|one| json!(one)).collect(),
        });
        self.until("places", |message| match message {
            FromProvider::Found { id: own, found } if *own == id => Some(found.clone()),
            _ => None,
        })
    }

    /// Waits until the empty choice of a widget says this.
    fn says_as_usual(&mut self, wanted: &str) {
        self.until(wanted, |message| {
            let FromProvider::Actions { actions } = message else {
                return None;
            };
            let field = actions[0].fields.iter().find(|field| field.key == "place");
            let FieldKind::Choice { options, .. } = &field?.kind else {
                return None;
            };
            (options.first()?.label == wanted).then_some(())
        });
    }

    fn ask(&mut self, name: &str) -> Result<Value, String> {
        self.send(ToProvider::Ask {
            id: 7,
            from: "page".into(),
            from_name: "Page".into(),
            name: name.into(),
            with: Value::Null,
        });
        self.until("answer", |message| match message {
            FromProvider::Answer { id: 7, result } => Some(match result {
                Outcome::Ok(value) => Ok(value.clone()),
                Outcome::Error(problem) => Err(problem.clone()),
            }),
            _ => None,
        })
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Stop);
        let ended = self.thread.take().unwrap().join();
        if !std::thread::panicking() {
            ended.unwrap();
        }
    }
}

fn texts(drawing: &Drawing) -> Vec<String> {
    let text = |shape: &Shape| match shape {
        Shape::Text { text, .. } => Some(text.clone()),
        _ => None,
    };
    drawing.shapes.iter().filter_map(text).collect()
}

fn folder() -> TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn rain_goes_to_the_deck_only_when_somebody_wants_it_and_sees_it() {
    let sydney = "-33.87 151.21 Sydney";
    let (address, requests) = server(vec![]);
    let folder = folder();
    let mut stage = Stage::new(&address, folder.path(), sydney);
    let sky = |message: &FromProvider| match message {
        FromProvider::Sky { half, weather } => Some((*half, *weather)),
        _ => None,
    };
    let busy = |message: &FromProvider| match message {
        FromProvider::Busy { is_on } => Some(*is_on),
        _ => None,
    };
    assert_eq!(stage.until("half", sky), (Some(Half::South), None));
    stage.send(ToProvider::Awake { is_on: true });
    assert!(requests.recv_timeout(QUIET).is_err());

    // No item shows the weather, and there is one request for the deck.
    stage.send(ToProvider::Awake { is_on: false });
    stage.options(&address, json!({"place": sydney, "sky": true}));
    assert!(stage.until("busy", busy));
    assert!(requests.recv_timeout(QUIET).is_err());
    stage.send(ToProvider::Awake { is_on: true });
    let request = requests.recv_timeout(WAIT).unwrap();
    assert!(request.path.contains("latitude=-33.87"));
    let (_, weather) = stage.until("rain", sky);
    let weather = weather.unwrap();
    assert_eq!((weather.kind, weather.amount), (Kind::Rain, Amount::Medium));
    assert!((clock() + 5000..=clock() + 5400).contains(&weather.until));
    // An item with the same place uses the same answer.
    stage.show("a", json!({}));
    stage.reads("a", "Sydney");
    assert!(requests.recv_timeout(QUIET).is_err());

    stage.options(&address, json!({"place": sydney, "sky": false}));
    assert_eq!(stage.until("end", sky), (Some(Half::South), None));
    // Without a place, the switch does nothing.
    stage.options(&address, json!({"place": "", "sky": true}));
    assert_eq!(stage.until("nothing", sky), (None, None));
}

#[test]
fn nothing_is_asked_before_there_is_a_place() {
    let (address, requests) = server(vec![]);
    let folder = folder();
    let mut stage = Stage::new(&address, folder.path(), "");
    stage.show("a", json!({}));
    stage.reads("a", "Choose a place");
    assert!(stage.ask("now").unwrap_err().contains("Choose a place"));
    // Coordinates need no search.
    let found = stage.look_up(1, "52.5243, 13.4105", &[]);
    let place = found.only().unwrap();
    assert_eq!(
        (&place.value, &*place.label),
        (&json!("52.52 13.41"), "52.52, 13.41")
    );
    assert_eq!(stage.look_up(2, BERLIN, &[]).options[0].label, "Berlin");
    assert!(stage.look_up(3, " ", &[]).note.contains("coordinates"));
    // An old text is not searched for by showing the item.
    stage.set("a", json!({"search": "Paris"}));
    assert!(requests.recv_timeout(QUIET).is_err());

    stage.set("a", json!({"place": place.value}));
    stage.reads("a", "21°");
    let request = requests.recv_timeout(WAIT).unwrap();
    let wanted = "/v1/forecast?latitude=52.52&longitude=13.41&current=";
    assert!(request.path.starts_with(wanted), "{}", request.path);
    let agent = request.agent.strip_prefix("usrdeck/").unwrap();
    assert!(agent.len() < 12 && !agent.contains(' '));
}

#[test]
fn items_share_an_answer_and_it_is_kept() {
    let (address, requests) = server(vec![]);
    let folder = folder();
    let mut stage = Stage::new(&address, folder.path(), BERLIN);
    stage.show("a", json!({}));
    stage.show("b", json!({"show": "days", "place": "52.52 13.41 Home"}));
    stage.reads("b", "Today");
    stage.send(ToProvider::Hide { item: "a".into() });
    stage.show("a", json!({}));
    stage.reads("a", "Berlin");
    assert!(requests.recv_timeout(WAIT).is_ok());
    assert!(requests.recv_timeout(QUIET).is_err());
    drop(stage);

    let mut stage = Stage::new(&address, folder.path(), BERLIN);
    stage.show("a", json!({}));
    stage.reads("a", "21°");
    assert!(requests.recv_timeout(QUIET).is_err());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = std::fs::metadata(folder.path().join("weather.json")).unwrap();
        assert_eq!(file.permissions().mode() & 0o777, 0o600);
    }
}

#[test]
fn an_old_answer_is_shown_without_a_network() {
    let folder = folder();
    let mut reports = Reports::load(folder.path().join("weather.json"));
    let time = clock() - 5 * 60 * 60;
    let report = Report::read(&answer(time), time).unwrap();
    reports.put("52.52 13.41".into(), report);
    // Nobody listens there.
    let mut stage = Stage::new("http://127.0.0.1:9", folder.path(), BERLIN);
    stage.show("a", json!({}));
    stage.reads("a", "5 h ago");
    let now = stage.ask("now").unwrap();
    assert_eq!(now["updated"], time);
}

#[test]
fn places_are_found_without_an_item() {
    let (address, requests) = server(vec![200, 500, 429]);
    let folder = folder();
    let mut stage = Stage::new(&address, folder.path(), "");
    let found = stage.look_up(1, "Berlin, germany ", &[]);
    assert_eq!(found.options.len(), 1);
    assert_eq!(
        found.options[0].value,
        "52.52 13.41 Berlin, Land Berlin, Germany"
    );
    assert_eq!(found.options[0].full_name(), "Berlin, Land Berlin, Germany");
    let request = requests.recv_timeout(WAIT).unwrap();
    assert_eq!(request.path, "/v1/search?name=Berlin&count=20&format=json");

    // A search that failed says why, without the text.
    let offline = stage.look_up(2, "Berlin", &[]).problem;
    assert_eq!(offline.as_deref(), Some(Problem::Offline.text()));
    let busy = stage.look_up(3, "Berlin", &[]).problem;
    assert_eq!(busy.as_deref(), Some(Problem::Busy.text()));
    assert_eq!(stage.look_up(4, "Berlin", &[]).options.len(), 2);
}

#[test]
fn places_in_use_are_suggested_with_their_names() {
    let (address, _requests) = server(vec![]);
    let folder = folder();
    let mut stage = Stage::new(&address, folder.path(), "52.52 13.41 Berlin, Germany");
    stage.says_as_usual("As in the plugin: Berlin");
    stage.show("a", json!({"place": "48.86 2.35 Paris, France"}));
    let known = ["41.89 12.48 Rome, Italy", "not a place"];
    let found = stage.look_up(1, "", &known);
    let names: Vec<_> = found.options.iter().map(Choice::full_name).collect();
    assert_eq!(names, ["Rome, Italy", "Berlin, Germany", "Paris, France"]);
    // The deck has less room.
    stage.reads("a", "Paris");
    let long = stage.said.iter().any(|message| match message {
        FromProvider::Draw { drawing, .. } => {
            texts(drawing).iter().any(|text| text.contains("France"))
        }
        _ => false,
    });
    assert!(!long);
}

#[test]
fn after_an_error_it_waits_and_says_nothing_about_the_place() {
    let (address, requests) = server(vec![500, 404]);
    let folder = folder();
    let mut stage = Stage::new(&address, folder.path(), BERLIN);
    stage.show("a", json!({}));
    stage.reads("a", "cannot be reached");
    stage.send(ToProvider::KeyDown { item: "a".into() });
    let problem = stage.until("problem", |message| match message {
        FromProvider::Failed { message, .. } => Some(message.clone()),
        _ => None,
    });
    assert_eq!(problem, Problem::Offline.text());
    assert!(requests.recv_timeout(WAIT).is_ok());
    assert!(requests.recv_timeout(QUIET).is_err());
    stage.reads("a", "does not answer as expected");
    stage.reads("a", "21°");
    let said = stage.said.iter().filter(|message| {
        matches!(
            message,
            FromProvider::Failed { .. } | FromProvider::Log { .. }
        )
    });
    let said = format!("{:?}", said.collect::<Vec<_>>());
    assert!(!said.contains("Berlin") && !said.contains("52.5"));
}

#[test]
fn too_many_requests_stop_all_of_them() {
    let (address, requests) = server(vec![429]);
    let folder = folder();
    let mut stage = Stage::new(&address, folder.path(), BERLIN);
    stage.show("a", json!({}));
    stage.reads("a", "too many requests");
    stage.show("b", json!({"place": "48.86 2.35 Paris"}));
    stage.reads("b", "too many requests");
    assert_eq!(stage.ask("now"), Err(Problem::Busy.text().into()));
    assert!(requests.recv_timeout(WAIT).is_ok());
    assert!(requests.recv_timeout(Duration::from_millis(1200)).is_err());
}

#[test]
fn half_an_address_is_not_used() {
    let (first, old_requests) = server(vec![]);
    let (second, requests) = server(vec![]);
    let folder = folder();
    let mut stage = Stage::new(&first, folder.path(), BERLIN);
    stage.show("a", json!({}));
    stage.reads("a", "21°");
    assert!(old_requests.recv_timeout(WAIT).is_ok());
    stage.options(
        &first,
        json!({"place": BERLIN, "server": "http://127.0.0.1:1"}),
    );
    let paid = format!("{second}/?apikey=k");
    stage.options(&first, json!({"place": BERLIN, "server": paid}));
    let request = requests.recv_timeout(WAIT).unwrap();
    assert!(request.path.ends_with("&apikey=k"));
    stage.options(
        &first,
        json!({"place": BERLIN, "server": "http://example.org"}),
    );
    stage.until("status", |message| match message {
        FromProvider::Options(options) => (options.status == Problem::Address.text()).then_some(()),
        _ => None,
    });
}

#[test]
fn the_dial_goes_through_the_views_and_it_comes_back() {
    let (address, _requests) = server(vec![]);
    let folder = folder();
    let mut stage = Stage::new(&address, folder.path(), BERLIN);
    stage.show("a", json!({"change": "none"}));
    stage.reads("a", "Berlin");
    let turn = |steps| ToProvider::DialTurn {
        item: "a".into(),
        dial: 0,
        steps,
        pressed: false,
    };
    stage.send(turn(-1));
    stage.reads("a", "Today");
    stage.reads("a", "Berlin");
    // With an animation, which ends.
    stage.show(
        "a",
        json!({"show": "turns", "turn-now": false, "seconds": 0, "clock": "24"}),
    );
    stage.reads("a", ":00");
    stage.send(ToProvider::KeyDown { item: "a".into() });
    stage.reads("a", "Today");
}

#[test]
fn pages_get_the_weather_but_not_the_place() {
    let (address, requests) = server(vec![]);
    let folder = folder();
    let mut stage = Stage::new(&address, folder.path(), BERLIN);
    let now = stage.ask("now").unwrap();
    assert_eq!(
        (&now["temperature"], &now["wind"]),
        (&json!(21.4), &json!(14.3))
    );
    let hours = stage.ask("hours").unwrap();
    let days = stage.ask("days").unwrap();
    assert_eq!(
        (&days[0]["high"], &days[1]["in_days"]),
        (&json!(24.6), &json!(1))
    );
    assert!(hours.as_array().unwrap().len() > 40);
    assert!(stage.ask("place").is_err());
    stage.send(ToProvider::Listened { is_on: true });
    let told = stage.until("event", |message| match message {
        FromProvider::Emit { name, with } => {
            assert_eq!(name, "change");
            Some(with.clone())
        }
        _ => None,
    });
    assert_eq!(told, now);
    for value in [now, hours, days] {
        let text = value.to_string();
        assert!(!text.contains("Berlin") && !text.contains("52.5"));
    }
    assert!(requests.recv_timeout(WAIT).is_ok());
    assert!(requests.recv_timeout(QUIET).is_err());
}
