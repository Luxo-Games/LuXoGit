//! Single-window Windows host. The Direct3D renderer embeds its shader
//! bytecode, avoiding a GLSL compiler and linker in the application process.
mod graphics;

use crate::{Client, DesktopResult};
use eframe::egui::{Context, ViewportBuilder, ViewportCommand, ViewportId};
use egui_winit::winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};
use graphics::Graphics;
use std::time::Instant;

pub fn run(
    viewport: ViewportBuilder,
    create: impl FnOnce(&Context, &str) -> Box<dyn Client>,
) -> DesktopResult {
    let events = EventLoop::<Instant>::with_user_event().build()?;
    let proxy = events.create_proxy();
    let ctx = Context::default();
    // Includes wakeups from background repository and inspector jobs.
    ctx.set_request_repaint_callback(move |request| {
        if let Some(deadline) = Instant::now().checked_add(request.delay) {
            let _ = proxy.send_event(deadline);
        }
    });
    let mut host = Host {
        init: Some((ctx, viewport, create)),
        active: None,
        repaint: None,
        result: Ok(()),
    };
    events.run_app(&mut host)?;
    host.result
}

struct Host<F> {
    init: Option<(Context, ViewportBuilder, F)>,
    active: Option<Desktop>,
    repaint: Option<Instant>,
    result: DesktopResult,
}

impl<F: FnOnce(&Context, &str) -> Box<dyn Client>> ApplicationHandler<Instant> for Host<F> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let Some((ctx, viewport, create)) = self.init.take() else {
            return;
        };
        match Desktop::new(events, ctx, viewport, create) {
            Ok(mut desktop) => {
                // A hidden HWND may never receive a paint event. Submit its
                // first frame synchronously before showing the window.
                if let Err(err) = desktop.redraw(events) {
                    self.result = Err(err);
                    events.exit();
                    return;
                }
                self.active = Some(desktop);
            }
            Err(err) => {
                self.result = Err(err);
                events.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, at: Instant) {
        self.repaint = Some(self.repaint.map_or(at, |old| old.min(at)));
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if let Some(at) = self.repaint {
            if at > Instant::now() {
                events.set_control_flow(ControlFlow::WaitUntil(at));
                return;
            }
            self.repaint = None;
            if let Some(active) = &self.active {
                active.window.request_redraw();
            }
        }
        events.set_control_flow(ControlFlow::Wait);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(desktop) = &mut self.active else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::RedrawRequested => {
                self.repaint = None;
                if let Err(err) = desktop.redraw(events) {
                    self.result = Err(err);
                    events.exit();
                }
            }
            _ => {
                if desktop
                    .input
                    .on_window_event(&desktop.window, &event)
                    .repaint
                {
                    desktop.window.request_redraw();
                }
            }
        }
    }
}

struct Desktop {
    // Drop the swap chain before its window.
    graphics: Graphics,
    window: Window,
    input: egui_winit::State,
    client: Box<dyn Client>,
    previous_cpu: f32,
    first_frame: bool,
}

impl Desktop {
    fn new(
        events: &ActiveEventLoop,
        ctx: Context,
        viewport: ViewportBuilder,
        create: impl FnOnce(&Context, &str) -> Box<dyn Client>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let window = egui_winit::create_window(&ctx, events, &viewport.with_visible(false))?;
        let graphics = Graphics::new(&window)?;
        let input = egui_winit::State::new(
            ctx.clone(),
            ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(8192),
        );
        let client = create(&ctx, graphics.backend);
        Ok(Self {
            graphics,
            window,
            input,
            client,
            previous_cpu: 0.0,
            first_frame: true,
        })
    }

    fn redraw(&mut self, events: &ActiveEventLoop) -> DesktopResult {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        let started = Instant::now();
        let ctx = self.input.egui_ctx().clone();
        let mut raw = self.input.take_egui_input(&self.window);
        let info = raw.viewports.entry(ViewportId::ROOT).or_default();
        egui_winit::update_viewport_info(info, &ctx, &self.window, self.first_frame);
        self.client.raw_input_hook(&ctx, &mut raw);
        let output = ctx.run(raw, |ctx| self.client.update(ctx, self.previous_cpu));
        let (paint, platform, mut viewports) = egui_directx11::split_output(output);
        self.input.handle_platform_output(&self.window, platform);
        if let Some(viewport) = viewports.remove(&ViewportId::ROOT) {
            if viewport.commands.contains(&ViewportCommand::Close) {
                events.exit();
                return Ok(());
            }
            egui_winit::process_viewport_commands(
                &ctx,
                &mut Default::default(),
                viewport.commands,
                &self.window,
                &mut Vec::new(),
            );
        }
        self.graphics.draw(size, &ctx, paint)?;
        self.window.pre_present_notify();
        self.previous_cpu = started.elapsed().as_secs_f32();
        #[cfg(feature = "g4")]
        let presenting = Instant::now();
        self.graphics.present()?;
        #[cfg(feature = "g4")]
        self.client
            .presented(self.previous_cpu, presenting.elapsed());
        if self.first_frame {
            self.first_frame = false;
            self.window.set_visible(true);
        }
        Ok(())
    }
}
