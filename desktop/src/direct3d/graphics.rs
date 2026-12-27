use eframe::egui;
use egui_winit::winit::{
    dpi::PhysicalSize,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
    core::{Interface, Result},
};

pub(super) struct Graphics {
    pub backend: &'static str,
    renderer: egui_directx11::Renderer,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap: IDXGISwapChain,
    pace_on_output: bool,
    view: Option<ID3D11RenderTargetView>,
    size: PhysicalSize<u32>,
}

impl Graphics {
    pub fn new(window: &Window) -> Result<Self> {
        Self::create(window, D3D_DRIVER_TYPE_HARDWARE)
            .or_else(|_| Self::create(window, D3D_DRIVER_TYPE_WARP))
    }

    fn create(window: &Window, driver: D3D_DRIVER_TYPE) -> Result<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle().unwrap().as_raw() else {
            unreachable!()
        };
        let hwnd = HWND(handle.hwnd.get() as _);
        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ..Default::default()
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            OutputWindow: hwnd,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        let (mut swap, mut device, mut context) = (None, None, None);
        // SAFETY: the window outlives the swap chain and all outputs are writable.
        unsafe {
            D3D11CreateDeviceAndSwapChain(
                None,
                driver,
                Default::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                None,
                D3D11_SDK_VERSION,
                Some(&desc),
                Some(&mut swap),
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let (swap, device, context) = (swap.unwrap(), device.unwrap(), context.unwrap());
        // SAFETY: these interfaces belong to the same live device and HWND.
        unsafe {
            let factory: IDXGIFactory = swap.GetParent()?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            device.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1)?;
        }
        let renderer = egui_directx11::Renderer::new(&device)?;
        Ok(Self {
            backend: if driver == D3D_DRIVER_TYPE_WARP {
                "d3d11-warp"
            } else {
                "d3d11"
            },
            renderer,
            device,
            context,
            swap,
            pace_on_output: driver == D3D_DRIVER_TYPE_HARDWARE,
            view: None,
            size: window.inner_size(),
        })
    }

    pub fn draw(
        &mut self,
        size: PhysicalSize<u32>,
        ctx: &egui::Context,
        paint: egui_directx11::RendererOutput,
    ) -> Result<()> {
        // SAFETY: only the window thread owns the immediate context. Release
        // all back-buffer references before resizing and recreate the view.
        unsafe {
            if size != self.size {
                self.context.ClearState();
                self.view = None;
                self.swap.ResizeBuffers(
                    0,
                    size.width,
                    size.height,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                self.size = size;
            }
            if self.view.is_none() {
                let buffer: ID3D11Texture2D = self.swap.GetBuffer(0)?;
                self.device
                    .CreateRenderTargetView(&buffer, None, Some(&mut self.view))?;
            }
            let view = self.view.as_ref().unwrap();
            self.context
                .ClearRenderTargetView(view, &[0.07, 0.08, 0.09, 1.0]);
        }
        let view = self.view.as_ref().unwrap();
        at_output_scale(ctx, || {
            self.renderer.render(&self.context, view, ctx, paint)
        })
    }

    pub fn present(&mut self) -> Result<()> {
        // SAFETY: present on the same thread that owns the window.
        unsafe {
            // Pace one submission per refresh without making the flip queue
            // hold each frame for a full interval. Follow the window between
            // monitors and keep tearing disabled.
            if self.pace_on_output
                && let Ok(output) = self.swap.GetContainingOutput()
            {
                self.swap.Present(0, DXGI_PRESENT(0)).ok()?;
                self.pace_on_output = output.WaitForVBlank().is_ok();
                Ok(())
            } else {
                // WARP, unavailable displays and failed waits use DXGI sync.
                self.swap.Present(1, DXGI_PRESENT(0)).ok()
            }
        }
    }
}

// egui-directx11 0.12 multiplies vertices and scissors by the zoom factor
// even though FullOutput already includes it. Keep the output scale intact
// for glyph pixel snapping, and neutralize only that second multiplication.
fn at_output_scale<T>(ctx: &egui::Context, draw: impl FnOnce() -> T) -> T {
    let zoom = ctx.zoom_factor();
    if zoom == 1.0 {
        return draw();
    }
    ctx.options_mut(|options| options.zoom_factor = 1.0);
    let result = draw();
    ctx.options_mut(|options| options.zoom_factor = zoom);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_applies_once_and_survives_a_render_error() {
        let ctx = egui::Context::default();
        ctx.set_zoom_factor(1.25);
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(1.5);
        let output = ctx.run(input, |_| {});
        let drawn: std::result::Result<(), ()> = at_output_scale(&ctx, || {
            assert_eq!(output.pixels_per_point * ctx.zoom_factor(), 1.875);
            Err(())
        });
        assert!(drawn.is_err());
        assert_eq!(ctx.zoom_factor(), 1.25);
    }
}
