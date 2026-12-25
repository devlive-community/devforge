//! Notices of the operating system, for a user who is looking at something else.

/// Shows `title` and `body` where the system shows notices; without a way to, nothing.
///
/// macOS asks the user the first time, and only an installed application may show any: one
/// started from its build folder has no identity there. On Windows, where that too takes an
/// installed identity, the button in the taskbar flashes and that is all.
#[cfg(target_os = "macos")]
pub fn show(title: &str, body: &str) {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSBundle, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
        UNUserNotificationCenter,
    };

    // The center ends a process without an identity.
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    let (title, body) = (title.to_string(), body.to_string());
    let answered = RcBlock::new(move |granted: Bool, _| {
        if !granted.as_bool() {
            return;
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&title));
        content.setBody(&NSString::from_str(&body));
        // One of the same name is replaced: the last one is what counts.
        let name = NSString::from_str("agent");
        let request =
            UNNotificationRequest::requestWithIdentifier_content_trigger(&name, &content, None);
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, None);
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert,
            &answered,
        );
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn show(title: &str, body: &str) {
    // Part of most desktops; its words are arguments, never read by a shell.
    let started = std::process::Command::new("notify-send")
        .args(["--app-name=DevForge", "--", title, body])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = started {
        std::thread::spawn(move || child.wait());
    }
}

#[cfg(windows)]
pub fn show(_title: &str, _body: &str) {}
