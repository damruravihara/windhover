use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Builder, Manager, WindowEvent, Wry};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
};
use windows::core::Interface;

pub fn manage_memory(builder: Builder<Wry>) -> Builder<Wry> {
    // Minimize and restore both deliver resize events. Ordinary resizing
    // should not repeatedly ask WebView2 to release resources.
    let hidden = AtomicBool::new(false);
    builder.on_window_event(move |window, event| {
        if window.label() != "main" || !matches!(event, WindowEvent::Resized(_)) {
            return;
        }
        let Ok(minimized) = window.is_minimized() else {
            return;
        };
        if minimized == hidden.load(Ordering::Relaxed) {
            return;
        }
        let Some(main) = window.get_webview_window("main") else {
            return;
        };
        // Keep the taskbar window and mailbox alive. Suspending the page
        // would also stop scheduled mail checks.
        let webview = main.as_ref();
        let result = if minimized {
            webview.hide()
        } else {
            webview.show()
        };
        if result.is_err() {
            return;
        }
        hidden.store(minimized, Ordering::Relaxed);
        request_memory_target(&main, minimized);
    })
}

pub fn request_memory_target(webview: &tauri::WebviewWindow, low: bool) {
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };

    // Tauri runs this closure on the controller's UI thread. Older
    // runtimes can still hide the view without supporting the memory hint.
    let _ = webview.with_webview(move |view| unsafe {
        if let Ok(core) = view.controller().CoreWebView2() {
            if let Ok(target) = core.cast::<ICoreWebView2_19>() {
                let _ = target.SetMemoryUsageTargetLevel(level);
            }
        }
    });
}
