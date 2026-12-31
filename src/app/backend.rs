//! Presenter de ventana. Escritorio usa SDL GPU; Vita usa SDL Renderer.

use crate::present::{Frame, GpuPresenter, RendererPresenter, Store};
use sdl3::video::Window;

pub(super) enum Backend {
    #[cfg(not(target_os = "vita"))]
    Gpu {
        presenter: GpuPresenter,
        window: Window,
    },
    Soft(RendererPresenter),
}

impl Backend {
    pub(super) fn open(window: Window) -> Result<Self, String> {
        #[cfg(not(target_os = "vita"))]
        {
            match GpuPresenter::for_window(&window) {
                Ok(presenter) => return Ok(Self::Gpu { presenter, window }),
                Err(error) => {
                    log::warn!("SDL GPU unavailable ({error}); using SDL Renderer");
                }
            }
        }
        Ok(Self::Soft(RendererPresenter::from_window(window)?))
    }

    pub(super) fn window(&self) -> &Window {
        match self {
            #[cfg(not(target_os = "vita"))]
            Self::Gpu { window, .. } => window,
            Self::Soft(soft) => soft.window(),
        }
    }

    pub(super) fn window_mut(&mut self) -> &mut Window {
        match self {
            #[cfg(not(target_os = "vita"))]
            Self::Gpu { window, .. } => window,
            Self::Soft(soft) => soft.window_mut(),
        }
    }

    pub(super) fn pump(&mut self, store: &Store) -> Result<(), String> {
        match self {
            #[cfg(not(target_os = "vita"))]
            Self::Gpu { presenter, .. } => presenter.pump_uploads(store),
            Self::Soft(soft) => soft.pump_uploads(store),
        }
    }

    pub(super) fn submit(&mut self, store: &Store, frame: &Frame) -> Result<(), String> {
        match self {
            #[cfg(not(target_os = "vita"))]
            Self::Gpu { presenter, window } => presenter.present_window(window, store, frame),
            Self::Soft(soft) => soft.submit(store, frame),
        }
    }

    pub(super) fn capture(
        &mut self,
        store: &Store,
        frame: &Frame,
        logical: (u32, u32),
    ) -> Result<Vec<u8>, String> {
        match self {
            #[cfg(not(target_os = "vita"))]
            Self::Gpu { presenter, window } => {
                let (w, h) = window.size_in_pixels();
                presenter.submit_offscreen(store, frame, w, h)?;
                let pixels = presenter.capture(store, w, h)?;
                if (w, h) == logical {
                    Ok(pixels)
                } else {
                    Ok(crate::vm::resample_nearest(
                        &pixels, w, h, logical.0, logical.1,
                    ))
                }
            }
            Self::Soft(soft) => {
                soft.submit(store, frame)?;
                let (w, h, pixels) = soft.capture(store)?;
                if (w, h) == logical {
                    Ok(pixels)
                } else {
                    Ok(crate::vm::resample_nearest(
                        &pixels, w, h, logical.0, logical.1,
                    ))
                }
            }
        }
    }
}
