//! The number on the app's icon in the Dock.

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use objc2_foundation::NSString;

/// How many people ask to come in. With nobody the number goes away. Only works on the main thread, where the UI
/// runs. Tests pass a function of their own to the window instead, see `ui::outside`.
pub fn show_requests(waiting: usize) {
    let Some(main_thread) = MainThreadMarker::new() else {
        tracing::warn!("the Dock can only be changed on the main thread");
        return;
    };
    let number = label(waiting).map(|number| NSString::from_str(&number));
    NSApplication::sharedApplication(main_thread)
        .dockTile()
        .setBadgeLabel(number.as_deref());
}

fn label(waiting: usize) -> Option<String> {
    (waiting > 0).then(|| waiting.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_leaves_no_number() {
        assert_eq!(label(0), None);
        assert_eq!(label(3).as_deref(), Some("3"));
    }
}
