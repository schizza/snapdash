//! Minimal reproduction harness for "many widgets freeze the app on Windows".
//!
//! Opens N small frameless transparent windows (like snapdash widgets) and
//! feeds the app one message every 50 ms (like Home Assistant state changes).
//! Every message makes iced redraw all windows. The harness measures how
//! late each message reaches `update` - the event-loop latency a user feels
//! as "cannot click, cannot drag".

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use iced::widget::{container, text};
use iced::{Color, Element, Length, Size, Subscription, Task, window};

const TICK: Duration = Duration::from_millis(50);
const WARMUP_TICKS: usize = 10;
const MEASURED_TICKS: usize = 40;
const WATCHDOG: Duration = Duration::from_secs(90);

static STATS: Mutex<Stats> = Mutex::new(Stats::new());

/// How many `RedrawRequested` events each window really received. Counted
/// inside the subscription filter and never turned into a message, so the
/// counting itself cannot cause further redraws.
static REDRAWS: Mutex<Option<HashMap<window::Id, u32>>> = Mutex::new(None);

struct Stats {
    latencies_ms: Vec<f64>,
    intervals_ms: Vec<f64>,
}

impl Stats {
    const fn new() -> Self {
        Self {
            latencies_ms: Vec::new(),
            intervals_ms: Vec::new(),
        }
    }

    fn report(&mut self, windows: usize, verdict: &str) {
        fn median(values: &mut [f64]) -> f64 {
            if values.is_empty() {
                return f64::NAN;
            }
            values.sort_by(|a, b| a.total_cmp(b));
            values[values.len() / 2]
        }
        let max = |values: &[f64]| values.iter().copied().fold(f64::NAN, f64::max);

        let lat_max = max(&self.latencies_ms);
        let int_max = max(&self.intervals_ms);
        let redraws = REDRAWS.lock().unwrap();
        let counts: Vec<u32> = redraws
            .as_ref()
            .map(|m| m.values().copied().collect())
            .unwrap_or_default();
        println!(
            "RESULT windows={windows} ticks={} interval_p50_ms={:.1} interval_max_ms={:.1} \
             latency_p50_ms={:.1} latency_max_ms={:.1} windows_redrawn={} redraws_min={} \
             redraws_max={} verdict={verdict}",
            self.intervals_ms.len(),
            median(&mut self.intervals_ms),
            int_max,
            median(&mut self.latencies_ms),
            lat_max,
            counts.len(),
            counts.iter().min().copied().unwrap_or(0),
            counts.iter().max().copied().unwrap_or(0),
        );
    }
}

struct App {
    wanted: usize,
    opened: usize,
    seen_ticks: usize,
    last_tick: Option<Instant>,
    counter: u64,
    /// Set by the very last message the app ever handles. Every window
    /// turns green on it, and nothing arrives afterwards to cover for a
    /// window that missed that one redraw.
    done: bool,
}

#[derive(Debug, Clone)]
enum Message {
    Opened(#[allow(dead_code)] window::Id),
    Tick(Instant),
}

fn windows_wanted() -> usize {
    std::env::var("STALL_WINDOWS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8)
}

fn boot() -> (App, Task<Message>) {
    let wanted = windows_wanted();

    let opens = (0..wanted).map(|i| {
        let (_id, open) = window::open(window::Settings {
            size: Size::new(180.0, 90.0),
            position: window::Position::Specific(iced::Point::new(
                10.0 + 190.0 * (i % 5) as f32,
                40.0 + 100.0 * (i / 5) as f32,
            )),
            decorations: false,
            transparent: true,
            resizable: false,
            ..window::Settings::default()
        });
        open.map(Message::Opened)
    });

    (
        App {
            wanted,
            opened: 0,
            seen_ticks: 0,
            last_tick: None,
            counter: 0,
            done: false,
        },
        Task::batch(opens),
    )
}

fn update(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::Opened(_) => {
            app.opened += 1;
            Task::none()
        }
        Message::Tick(fired_at) => {
            let now = Instant::now();
            app.counter += 1;
            app.seen_ticks += 1;

            if app.seen_ticks > WARMUP_TICKS {
                let mut stats = STATS.lock().unwrap();
                stats
                    .latencies_ms
                    .push(now.saturating_duration_since(fired_at).as_secs_f64() * 1e3);
                if let Some(last) = app.last_tick {
                    stats
                        .intervals_ms
                        .push(now.duration_since(last).as_secs_f64() * 1e3);
                }
            }
            app.last_tick = Some(now);

            if app.seen_ticks >= WARMUP_TICKS + MEASURED_TICKS {
                app.done = true;
                STATS.lock().unwrap().report(app.wanted, "completed");
                println!("FINAL_STATE_SET");
            }
            Task::none()
        }
    }
}

fn view(app: &App, _id: window::Id) -> Element<'_, Message> {
    let background = if app.done {
        Color::from_rgb8(0, 200, 0)
    } else {
        Color::from_rgb8(60, 60, 60)
    };

    container(text(format!("tick {}", app.counter)).size(20))
        .width(Length::Fill)
        .height(Length::Fill)
        .center(Length::Fill)
        .style(move |_| container::Style::default().background(background))
        .into()
}

fn subscription(app: &App) -> Subscription<Message> {
    let redraw_counter = iced::event::listen_raw(|event, _status, id| {
        if let iced::Event::Window(window::Event::RedrawRequested(_)) = event {
            *REDRAWS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .entry(id)
                .or_insert(0) += 1;
        }
        None
    });

    if app.opened < app.wanted || app.done {
        return redraw_counter;
    }
    Subscription::batch([
        redraw_counter,
        iced::time::every(TICK).map(Message::Tick),
    ])
}

fn main() -> iced::Result {
    let wanted = windows_wanted();
    std::thread::spawn(move || {
        std::thread::sleep(WATCHDOG);
        STATS.lock().unwrap().report(wanted, "watchdog_timeout");
        std::process::exit(0);
    });

    iced::daemon(boot, update, view)
        .subscription(subscription)
        .run()
}
