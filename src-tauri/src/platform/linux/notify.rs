use std::process::Command;

use crate::platform::logging::log_line;

use super::dirs::Dirs;

/// Shows an error through the notification portal in a Flatpak sandbox,
/// or through `notify-send` outside it. Falls back to logging on failure.
pub fn notify_error(dirs: &Dirs, summary: &str, body: &str) {
    send(dirs, summary, body);
}

/// Shows a desktop notification for routine information the user should
/// know about but that isn't an error, such as an available update. Same
/// delivery and fallback as [`notify_error`].
pub fn notify_info(dirs: &Dirs, summary: &str, body: &str) {
    send(dirs, summary, body);
}

fn send(dirs: &Dirs, summary: &str, body: &str) {
    let (program, args) = notification_command(dirs.in_flatpak, summary, body);
    let sent = Command::new(program)
        .args(args)
        .status()
        .map(|status| status.success())
        .unwrap_or(false);

    if !sent {
        log_line(dirs, &format!("notification failed: {summary}: {body}"));
    }
}

fn notification_command(
    in_flatpak: bool,
    summary: &str,
    body: &str,
) -> (&'static str, Vec<String>) {
    if in_flatpak {
        let details = format!(
            "{{'title': <'{}'>, 'body': <'{}'>}}",
            gvariant_escape(summary),
            gvariant_escape(body)
        );
        return (
            "gdbus",
            vec![
                "call".into(),
                "--session".into(),
                "--dest".into(),
                "org.freedesktop.portal.Desktop".into(),
                "--object-path".into(),
                "/org/freedesktop/portal/desktop".into(),
                "--method".into(),
                "org.freedesktop.portal.Notification.AddNotification".into(),
                "linh-notification".into(),
                details,
            ],
        );
    }
    (
        "notify-send",
        vec!["--app-name=Linh".into(), summary.into(), body.into()],
    )
}

fn gvariant_escape(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('\'', "\\'")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_uses_notification_portal() {
        let (program, args) = notification_command(true, "What's new", "a\\b\nhello");
        assert_eq!(program, "gdbus");
        assert!(args.contains(&"org.freedesktop.portal.Notification.AddNotification".to_string()));
        assert!(args.last().unwrap().contains("What\\'s new"));
        assert!(args.last().unwrap().contains("a\\\\b\\nhello"));
    }

    #[test]
    fn native_uses_notify_send() {
        let (program, args) = notification_command(false, "title", "body");
        assert_eq!(program, "notify-send");
        assert_eq!(args, ["--app-name=Linh", "title", "body"]);
    }
}
