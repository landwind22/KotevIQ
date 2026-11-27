//! Where the web view may navigate: only to the app's own bundle. A document link, a redirect
//! or injected markup that points anywhere else is refused, so no remote page ever loads.

/// Whether a URL, given as its parts, is the app's own bundle: `tauri://localhost` on macOS
/// and Linux, `http(s)://tauri.localhost` on Windows, and in a debug build the Vite dev server.
pub fn is_app_url(scheme: &str, host: Option<&str>, port: Option<u16>) -> bool {
    let bundle = matches!(
        (scheme, host, port),
        ("tauri", Some("localhost"), None) | ("http" | "https", Some("tauri.localhost"), None)
    );
    let dev_server = (scheme, host, port) == ("http", Some("localhost"), Some(DEV_SERVER_PORT));
    bundle || (dev_server && cfg!(debug_assertions))
}

/// The port `vite` serves `pnpm run dev:shell` on.
pub const DEV_SERVER_PORT: u16 = 5173;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_apps_own_bundle_is_navigable() {
        assert!(is_app_url("tauri", Some("localhost"), None));
        assert!(is_app_url("http", Some("tauri.localhost"), None));
        assert!(is_app_url("https", Some("tauri.localhost"), None));
        let refused = [
            ("https", Some("example.org"), None),
            ("http", Some("tauri.localhost.example.org"), None),
            ("http", Some("localhost"), Some(8080)),
            ("file", None, None),
            ("tauri", Some("localhost"), Some(80)),
            ("javascript", None, None),
            ("data", None, None),
        ];
        for (scheme, host, port) in refused {
            assert!(!is_app_url(scheme, host, port), "{scheme}://{host:?}:{port:?}");
        }
    }

    #[test]
    fn the_dev_server_is_reachable_only_in_a_debug_build() {
        assert_eq!(is_app_url("http", Some("localhost"), Some(DEV_SERVER_PORT)), cfg!(debug_assertions));
    }
}
