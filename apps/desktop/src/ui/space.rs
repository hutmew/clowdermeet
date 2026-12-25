use gpui_kit::{App, Pixels, Window, px};

use super::theme;

/// The page that a screen is laid out on. Its breakpoints and shares are those of the design.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    pub width: f32,
    pub height: f32,
}

impl Space {
    pub fn of(window: &Window, cx: &App) -> Self {
        let page = theme::page_size(window, cx);
        Self {
            width: page.width.as_f32(),
            height: page.height.as_f32(),
        }
    }

    pub fn is_up_to(self, width: f32) -> bool {
        self.width <= width
    }

    /// Everything stands in one column, and the panel lies over the pictures.
    pub fn is_narrow(self) -> bool {
        self.is_up_to(800.)
    }

    pub fn is_small(self) -> bool {
        self.is_up_to(655.)
    }

    pub fn is_low(self) -> bool {
        self.height <= 610.
    }

    /// `clamp(least, percent of the width, most)`
    pub fn across(self, least: f32, percent: f32, most: f32) -> Pixels {
        px((self.width * percent / 100.).max(least).min(most))
    }

    /// The same with the height.
    pub fn down(self, least: f32, percent: f32, most: f32) -> Pixels {
        px((self.height * percent / 100.).max(least).min(most))
    }

    /// The height of the bar over the pictures.
    pub fn roof(self) -> Pixels {
        match self {
            _ if self.is_low() => px(46.),
            _ if self.is_small() => px(56.),
            _ if self.is_narrow() => px(60.),
            _ => self.down(64., 8.4, 84.),
        }
    }

    /// The height of the bar with the controls.
    pub fn dock(self) -> Pixels {
        match self {
            _ if self.is_low() => px(62.),
            _ if self.is_small() => px(72.),
            _ if self.is_narrow() => px(76.),
            _ => self.down(82., 11.2, 113.),
        }
    }

    /// What is left between the two bars, if there is no notice.
    pub fn floor(self) -> f32 {
        self.height - (self.roof() + self.dock()).as_f32()
    }

    /// Beside everything.
    pub fn margin(self) -> Pixels {
        match self {
            _ if self.is_small() => px(10.),
            _ if self.is_narrow() => px(14.),
            _ => self.across(16., 2., 32.),
        }
    }

    /// Between the pictures.
    pub fn gap(self) -> Pixels {
        match self {
            _ if self.is_small() => px(8.),
            _ if self.is_narrow() => px(10.),
            _ => self.across(10., 1., 18.),
        }
    }

    pub fn radius(self) -> Pixels {
        match self.is_narrow() {
            true => px(13.),
            false => px(19.),
        }
    }
}
