//! The icons of the design. Each is drawn on a square of 24, in the colour of the text around it.

use gpui_kit::prelude::*;
use gpui_kit::{Pixels, Rgba, Svg, px, svg};

const BRAND: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 36" fill="none" stroke="currentColor" stroke-width="5.6" stroke-linecap="round"><path d="M4 16v5M13 8v19M22 5v26M31 13v10"/></svg>"#;

macro_rules! icons {
    ($($name:ident => $drawing:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon {
            /// The mark of the product.
            Brand,
            $($name,)*
        }

        impl Icon {
            fn source(self) -> &'static str {
                match self {
                    Self::Brand => BRAND,
                    $(Self::$name => concat!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"#,
                        $drawing,
                        "</svg>",
                    ),)*
                }
            }
        }
    };
}

icons! {
    Mic => r#"<rect x="9" y="2" width="6" height="13" rx="3"/><path d="M5 10v2a7 7 0 0 0 14 0v-2M12 19v3"/>"#,
    Muted => r#"<path d="M9 5a3 3 0 0 1 6 0v5M9 9v3a3 3 0 0 0 5.2 2M5 10v2a7 7 0 0 0 12 5m2-4v-3M12 19v3M3 3l18 18"/>"#,
    Camera => r#"<rect x="2" y="5" width="14" height="14" rx="3"/><path d="m16 10 5-3q1-1 1 .5v9q0 1.5-1 .5l-5-3"/>"#,
    NoCamera => r#"<path d="M8 5h5q3 0 3 3v3l5-3q1-1 1 0v9M3 5q-1 1-1 3v8q0 3 3 3h8q3 0 3-3M2 2l20 20"/>"#,
    Share => r#"<rect x="2" y="3" width="20" height="15" rx="2.5"/><path d="M8 22h8M12 14V7m-3.5 3.5L12 7l3.5 3.5"/>"#,
    People => r#"<circle cx="9" cy="8" r="3.75"/><path d="M2 20v-1c0-3 3-4.5 7-4.5s7 1.5 7 4.5v1M16 4.5c4 .7 4 6.3 0 7m2 3.5c2 .5 4 1.8 4 4v1"/>"#,
    Note => r#"<path d="M19 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5q0-2 2-2h6M7 9h3m-3 4h7m-7 4h5M17.5 1q.5 5 5 5.5-4.5.5-5 5.5-.5-5-5-5.5 4.5-.5 5-5.5Z"/>"#,
    Sparkle => r#"<path d="M10 3q1 8 8 9-7 1-8 9-1-8-8-9 7-1 8-9ZM19 2v6m-3-3h6m-2 11v4m-2-2h4"/>"#,
    Settings => r#"<path d="m9.5 3 .6-1h3.8l.6 1 .4 1.7 2 1.2 2-.6 1.1.4L22 9l-.4 1.1-1.4 1.2v1.9l1.4 1.3.3 1L20 18.7l-1.1.4-2-.6-2 1.1-.5 1.6-.7.8h-3.4l-.8-.8-.4-1.6-2-1.1-2 .6-1.1-.4-2-3.3.4-1.1 1.4-1.2v-2L2.4 10 2 9l2-3.3 1.1-.4 2 .6 2-1.2Z"/><circle cx="12" cy="12" r="3.3"/>"#,
    FullScreen => r#"<path d="M3 9V3h6m6 0h6v6M3 15v6h6m6 0h6v-6"/>"#,
    Grid => r#"<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>"#,
    Stage => r#"<rect x="2" y="4" width="20" height="16" rx="2"/><path d="M16 4v16m0-11h6m-6 6h6"/>"#,
    More => r#"<g fill="currentColor" stroke="none"><circle cx="5" cy="12" r="1.8"/><circle cx="12" cy="12" r="1.8"/><circle cx="19" cy="12" r="1.8"/></g>"#,
    Leave => r#"<path fill="currentColor" stroke="none" d="M1 13.7c0-3.3 5.4-6.1 11-6.1s11 2.8 11 6.1l-.7 2a1.5 1.5 0 0 1-1.9.8l-3.5-1.3a1.6 1.6 0 0 1-1-1.6v-1.8a12 12 0 0 0-7.8 0v1.8a1.6 1.6 0 0 1-1 1.6l-3.5 1.3a1.5 1.5 0 0 1-1.9-.8Z"/>"#,
    Down => r#"<path d="m6 9 6 6 6-6"/>"#,
    Up => r#"<path d="m6 15 6-6 6 6"/>"#,
    Right => r#"<path d="M4 12h16m-6-6 6 6-6 6"/>"#,
    Left => r#"<path d="M20 12H4m6-6-6 6 6 6"/>"#,
    Send => r#"<path d="M12 20V4m-6 6 6-6 6 6"/>"#,
    Close => r#"<path d="m6 6 12 12m0-12L6 18"/>"#,
    Check => r#"<path d="m5 12 4 4L19 6"/>"#,
    Ticked => r#"<path d="m5.5 12.5 4.5 4.5 8.5-10" stroke-width="3.6"/>"#,
    Done => r#"<circle cx="12" cy="12" r="9"/><path d="m8 12 3 3 5-6"/>"#,
    Tasks => r#"<rect x="5" y="4" width="14" height="17" rx="2"/><rect x="9" y="2" width="6" height="4" rx="1"/><path d="m9 13 2 2 4-5"/>"#,
    Hand => r#"<path d="M7 12V5a1.5 1.5 0 0 1 3 0v5-7a1.5 1.5 0 0 1 3 0v7-6a1.5 1.5 0 0 1 3 0v7-4a1.5 1.5 0 0 1 3 0v7a7 7 0 0 1-13 4l-4-6c-1-2 1.5-3.2 2.8-1.7L7 13Z"/>"#,
    Pin => r#"<path d="m14 3 7 7m-1-1-5 5-.5 4.5-9-9L10 9l5-5M10 14l-7 7"/>"#,
    Silent => r#"<path d="M3 9h4l5-5v16l-5-5H3Zm13 0 6 6m0-6-6 6"/>"#,
    Volume => r#"<path d="M3 9h4l5-5v16l-5-5H3Zm13 0q3 3 0 6m3-9q6 6 0 12"/>"#,
    Record => r#"<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="4" fill="currentColor" stroke="none"/>"#,
    Play => r#"<path d="m7 4 13 8-13 8Z" fill="currentColor"/>"#,
    Pause => r#"<path d="M8 5v14m8-14v14" stroke-width="4"/>"#,
    Stop => r#"<rect x="5" y="5" width="14" height="14" rx="2" fill="currentColor"/>"#,
    Folder => r#"<path d="M2 7V5a2 2 0 0 1 2-2h5l3 3h8q2 0 2 2v10q0 2-2 2H4q-2 0-2-2ZM3 9h18"/>"#,
    Copy => r#"<rect x="8" y="8" width="13" height="13" rx="2"/><path d="M16 5q0-2-2-2H5a2 2 0 0 0-2 2v9q0 2 2 2"/>"#,
    Plus => r#"<path d="M5 12h14M12 5v14"/>"#,
    Info => r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v5m0-9v.5"/>"#,
    Link => r#"<path d="m9 14 6-6m-4 9-2 2a5 5 0 0 1-7-7l3-3a5 5 0 0 1 6-1m2-3 1-1a5 5 0 0 1 7 7l-3 3a5 5 0 0 1-6 1"/>"#,
    File => r#"<path d="M14 2H6q-2 0-2 2v16q0 2 2 2h12q2 0 2-2V8Zm0 0v6h6M8 12h8m-8 4h5"/>"#,
    Wave => r#"<path d="M3 10v4m4-9v14m5-17v20m5-15v10m4-7v4"/>"#,
    Download => r#"<path d="M12 3v12m-5-5 5 5 5-5M3 16v4h18v-4"/>"#,
    Captions => r#"<rect x="2" y="4" width="20" height="16" rx="3"/><path d="M10 10q-4-3-4 2t4 2m8-4q-4-3-4 2t4 2"/>"#,
    Clock => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#,
    Eye => r#"<path d="M2 12q4-6.5 10-6.5T22 12q-4 6.5-10 6.5T2 12Z"/><circle cx="12" cy="12" r="3"/>"#,
    Search => r#"<circle cx="10.5" cy="10.5" r="7"/><path d="m21 21-5.5-5.5"/>"#,
    Pen => r#"<path d="m4 20 1-5L16 4q1.5-1.5 3 0l1 1q1.5 1.5 0 3L9 19Zm10-14 4 4"/>"#,
    NoEye => r#"<path d="M6.5 7.2Q4 9 2 12q4 6.5 10 6.5 2.7 0 5-1.3M10 5.7q1-.2 2-.2 6 0 10 6.5-1 1.6-2.3 2.9M10 10a3 3 0 0 0 4 4M3 3l18 18"/>"#,
}

/// Beside words that are smaller than a button's.
pub const SMALL: Pixels = px(16.);
/// In a button.
pub const NORMAL: Pixels = px(20.);

impl Icon {
    pub fn view(self, size: Pixels, color: impl Into<Rgba>) -> Svg {
        svg()
            .data(self.source().as_bytes())
            .flex_none()
            .size(size)
            .text_color(color.into())
    }
}
