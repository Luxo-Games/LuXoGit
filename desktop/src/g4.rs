//! Opt-in Windows G4 workload. Run the release build via tools/measure.ps1.
//! Only the input source is synthetic. The regular app, worker, widgets,
//! tessellator, GPU renderer and buffer swap all run in the native window.
use crate::{App, Settings, session::Session};
use eframe::egui::*;
use std::time::Instant;

const INPUTS: usize = 90;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Startup,
    Open,
    First,
    Second,
    Check,
    Scroll,
    Seek,
    Finished,
}

pub struct Run {
    app: App,
    started: Instant,
    phase: Phase,
    phase_start: Instant,
    target: String,
    last: Instant,
    sweep: usize,
    wheel: Option<(Instant, Id, f32)>,
    anchor: Option<(Id, f32)>,
    shift: f32,
    frames: Vec<f64>,
    cpu: Vec<f64>,
    delay: Vec<f64>,
    previous_cpu: f64,
    present_ms: Option<f64>,
    slow: Vec<serde_json::Value>,
    wide: bool,
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn summary(values: &mut [f64]) -> serde_json::Value {
    values.sort_by(f64::total_cmp);
    let at = |p: usize| values[(values.len() * p).div_ceil(100) - 1];
    serde_json::json!({"n":values.len(), "median":at(50), "p95":at(95),
        "max":at(100), "over_33":values.iter().filter(|&&v| v > 33.33).count()})
}

impl Run {
    pub fn new(mut app: App, started: Instant, renderer: &str) -> Self {
        app.settings = Settings::default();
        app.settings.transient = true;
        let startup = app.opening.is_none();
        println!(
            "{}",
            serde_json::json!({"phase":"setup", "renderer":renderer, "elapsed_ms":ms(started)})
        );
        Self {
            app,
            started,
            phase: if startup { Phase::Startup } else { Phase::Open },
            phase_start: Instant::now(),
            target: String::new(),
            last: Instant::now(),
            sweep: 0,
            wheel: None,
            anchor: None,
            shift: 0.0,
            frames: vec![],
            cpu: vec![],
            delay: vec![],
            previous_cpu: 0.0,
            present_ms: None,
            slow: vec![],
            wide: std::env::args_os().nth(3).as_deref() == Some(std::ffi::OsStr::new("--wide")),
        }
    }

    fn click(ctx: &Context, input: &mut RawInput, session: &Session, row: usize) {
        let response = ctx.read_response(session.row_id(row)).expect("visible row");
        let pos = response.rect.intersect(ctx.content_rect()).center();
        input.events.push(Event::PointerMoved(pos));
        for pressed in [true, false] {
            input.events.push(Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            });
        }
    }

    fn start_sweep(&mut self, top: f32) {
        let tab = &mut self.app.tabs[0];
        tab.top = top;
        tab.scroll_to = None;
        tab.workspace.prefs.sidebar = self.sweep != 2;
        self.frames.clear();
        self.cpu.clear();
        self.delay.clear();
        self.slow.clear();
        self.phase = Phase::Scroll;
        self.last = Instant::now();
    }

    fn scroll(&mut self, ctx: &Context, input: &mut RawInput) {
        let tab = &mut self.app.tabs[0];
        let now = Instant::now();
        // Two frames per input. Time the first completed frame in which
        // the tracked row actually moved, independent of scroll state.
        if let Some((start, _, _)) = self.wheel {
            let frame = now.duration_since(self.last).as_secs_f64() * 1000.0;
            self.frames.push(frame);
            self.cpu.push(self.previous_cpu);
            // Include near misses on either side of two 60 Hz refreshes.
            // Defer all output until the sweep ends.
            if frame > 25.0 {
                self.slow.push(serde_json::json!({
                    "frame": self.frames.len(), "interval_ms": frame,
                    "cpu_ms": self.previous_cpu, "present_ms": self.present_ms,
                }));
            }
            let shifted = self.shift;
            if shifted > 95.0 && self.delay.len() < self.frames.len().div_ceil(2) {
                self.delay
                    .push(now.duration_since(start).as_secs_f64() * 1000.0);
            }
            if self.frames.len() % 2 == 1 {
                self.last = now;
                return;
            }
            assert!((shifted - 96.0).abs() < 1.0, "unexpected shift {shifted}");
            self.wheel = None;
        }
        if self.delay.len() == INPUTS {
            let left = ctx
                .read_response(tab.row_id(tab.top as usize + 8))
                .unwrap()
                .rect
                .left();
            if self.wide && self.sweep == 2 {
                assert!(left < -5000.0, "did not reach the outer lanes: {left}");
            }
            let result = serde_json::json!({
                "phase":(["loading","deep","sidebar_off"][self.sweep]),
                "elapsed_ms":ms(self.started), "row_left":left,
                "rows":tab.entries.len(), "end_row":tab.top,
                "frame_ms":summary(&mut self.frames),
                "cpu_ms":summary(&mut self.cpu),
                "wheel_ms":summary(&mut self.delay),
                "slow_frames":self.slow,
            });
            println!("{result}");
            self.sweep += 1;
            match self.sweep {
                1 => {
                    self.phase_start = Instant::now();
                    tab.seek(ctx, self.target.clone(), false);
                    self.phase = Phase::Seek;
                }
                2 => {
                    self.start_sweep(50_000.0);
                    if self.wide {
                        // Exercise the rightmost lanes and subject at the far end of the scrollbar.
                        input.events.push(Event::PointerMoved(pos2(500.0, 205.0)));
                        input.events.extend((0..1500).map(|_| Event::MouseWheel {
                            unit: MouseWheelUnit::Point,
                            delta: vec2(-6.0, 0.0),
                            modifiers: Modifiers::NONE,
                        }));
                    }
                }
                _ => self.phase = Phase::Finished,
            }
            return;
        }
        if self.sweep == 0 {
            tab.load_more(ctx);
        }
        self.last = now;
        let (id, y) = self.anchor.unwrap();
        self.wheel = Some((now, id, y));
        input.events.push(Event::PointerMoved(pos2(500.0, 205.0)));
        // A 96-point trackpad burst in small steps avoids egui's multi-frame
        // coarse-wheel smoothing contaminating the following input sample.
        input.events.extend((0..16).map(|_| Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, -6.0),
            modifiers: Modifiers::NONE,
        }));
    }
}

impl crate::Client for Run {
    #[cfg(windows)]
    fn presented(&mut self, cpu: f32, present: std::time::Duration) {
        // The input hook runs before update. Associate Direct3D timings
        // with the frame that just finished, not the preceding update.
        self.previous_cpu = cpu as f64 * 1000.0;
        self.present_ms = Some(present.as_secs_f64() * 1000.0);
    }

    fn raw_input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        // Called once per native redraw, after the previous presentation.
        // Exclude physical input so another window cannot perturb the script.
        input.events.clear();
        input.dropped_files.clear();
        input.modifiers = Modifiers::NONE;
        assert!(self.started.elapsed().as_secs() < 150, "G4 timed out");
        assert!(self.app.error.is_none(), "{:?}", self.app.error);
        if self.phase == Phase::Startup {
            assert!(self.app.tabs.is_empty() && self.app.opening.is_none());
            if self.phase_start.elapsed().as_secs() >= 1 {
                println!(
                    "{}",
                    serde_json::json!({"phase":"startup_only", "elapsed_ms":ms(self.started)})
                );
                ctx.send_viewport_cmd(ViewportCommand::Close);
                self.phase = Phase::Finished;
            }
            return;
        }
        if self.phase == Phase::Scroll {
            self.scroll(ctx, input);
            return;
        }
        let Some(tab) = self.app.tabs.first_mut() else {
            return;
        };
        match self.phase {
            Phase::Open => {
                let first = ms(self.started);
                assert_eq!(tab.entries.len(), 256);
                assert_eq!(tab.repo.refs.len(), 2001);
                assert_eq!(
                    tab.entries[0].commit.parents.len(),
                    if self.wide { 256 } else { 2 }
                );
                self.target = tab
                    .repo
                    .refs
                    .iter()
                    .find(|r| r.name == "refs/heads/topic/0000")
                    .unwrap()
                    .tip
                    .clone();
                println!(
                    "{}",
                    serde_json::json!({"phase":"open","first_paint_ms":first,
                    "wide":self.wide, "scale":ctx.pixels_per_point(),
                    "width":ctx.content_rect().width(),"height":ctx.content_rect().height()})
                );
                tab.seek(ctx, self.target.clone(), true);
                assert!(tab.loading() && tab.seeking());
                self.phase_start = Instant::now();
                Self::click(ctx, input, tab, 2);
                self.phase = Phase::First;
            }
            Phase::First => {
                assert_eq!(tab.selected, Some(2));
                assert!(!tab.seeking(), "selecting a row must cancel the long jump");
                tab.load_more(ctx);
                assert!(tab.loading());
                Self::click(ctx, input, tab, 4);
                self.phase = Phase::Second;
            }
            Phase::Second => {
                assert_eq!(tab.selected, Some(4));
                println!(
                    "{}",
                    serde_json::json!({"phase":"clicks","both_applied_ms":ms(self.phase_start)})
                );
                self.phase = Phase::Check;
            }
            Phase::Check => {
                assert_eq!(tab.selected, Some(4));
                if !tab.loading()
                    && tab
                        .inspector
                        .as_ref()
                        .is_some_and(|p| p.loaded_for(&tab.entries[4].commit.id))
                {
                    println!(
                        "{}",
                        serde_json::json!({"phase":"latest","files_ms":ms(self.phase_start)})
                    );
                    tab.hide_details();
                    tab.workspace.focus_graph = false;
                    self.start_sweep(0.0);
                }
            }
            Phase::Seek => {
                if !tab.more() {
                    assert_eq!(tab.entries.len(), 100_000);
                    assert_eq!(tab.selected, Some(99_999));
                    assert_eq!(tab.entries[99_999].commit.id, self.target);
                    assert_eq!(tab.lane_count, if self.wide { 256 } else { 2 });
                    if self.wide {
                        assert_eq!(tab.entries[50_000].row.incoming.len(), 256);
                        assert_eq!(tab.entries[99_999].row.joins.len(), 255);
                    }
                    println!(
                        "{}",
                        serde_json::json!({"phase":"root","remaining_seek_ms":ms(self.phase_start),
                        "elapsed_ms":ms(self.started),"lanes":tab.lane_count,
                        "entry_bytes":size_of::<crate::session::Entry>()})
                    );
                    self.start_sweep(50_000.0);
                }
            }
            Phase::Finished => ctx.send_viewport_cmd(ViewportCommand::Close),
            Phase::Startup | Phase::Scroll => unreachable!(),
        }
    }

    fn update(&mut self, ctx: &Context, previous_cpu_seconds: f32) {
        self.previous_cpu = previous_cpu_seconds as f64 * 1000.0;
        self.app.update(ctx, previous_cpu_seconds);
        if self.phase == Phase::Scroll {
            let tab = &self.app.tabs[0];
            let id = tab.row_id(tab.top as usize + 8);
            self.anchor = Some((id, ctx.read_response(id).unwrap().rect.top()));
            if let Some((_, id, y)) = self.wheel {
                self.shift = y - ctx.read_response(id).expect("tracked row").rect.top();
            }
        }
        ctx.request_repaint();
    }
}
