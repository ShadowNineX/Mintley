mod epaper;
mod preview;

use std::{convert::Infallible, time::Instant};

use epaper::VirtualPanel;
use mintley::drivers::display::{DisplayDriver, FrameUpdate};
use preview::Framebuffer;
pub use preview::{FRAME_HEIGHT, touch_x_at};

pub struct PreviewDisplay {
    frame: Framebuffer,
    panel: VirtualPanel,
}

impl PreviewDisplay {
    pub fn new() -> Self {
        let frame = Framebuffer::new();
        let panel = VirtualPanel::new(frame.pixels());
        Self { frame, panel }
    }

    pub fn busy(&self) -> bool {
        self.panel.busy()
    }

    pub fn pixels(&self) -> &[u32] {
        self.panel.pixels()
    }

    pub fn preview(&mut self, enabled: bool) {
        self.panel.preview(enabled);
    }
}

impl DisplayDriver for PreviewDisplay {
    type Target = Framebuffer;
    type Error = Infallible;

    fn target(&mut self) -> &mut Framebuffer {
        &mut self.frame
    }

    fn present(&mut self, update: FrameUpdate) -> Result<bool, Infallible> {
        self.panel.request(update);
        Ok(self.panel.update(
            Instant::now(),
            self.frame.pixels(),
            update != FrameUpdate::Unchanged,
        ))
    }
}
