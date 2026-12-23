#[derive(Debug, Clone)]
pub struct ParsedUserAgent {
    pub browser_name: String,
    pub browser_version: Option<String>,
    pub os_name: String,
    pub os_version: Option<String>,
    pub device_category: String,
}

pub fn parse_user_agent(ua: &str) -> ParsedUserAgent {
    let lower = ua.to_ascii_lowercase();

    let (browser_name, browser_version) = detect_browser(ua, &lower);
    let (os_name, os_version) = detect_os(ua, &lower);
    let device_category = detect_device(&lower);

    ParsedUserAgent {
        browser_name,
        browser_version,
        os_name,
        os_version,
        device_category,
    }
}

fn extract_version_after(source: &str, marker: &str) -> Option<String> {
    let idx = source.find(marker)?;
    let rest = &source[idx + marker.len()..];
    let ver: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '_')
        .take(24)
        .collect();
    if ver.is_empty() {
        None
    } else {
        Some(ver.replace('_', "."))
    }
}

fn detect_browser(ua: &str, lower: &str) -> (String, Option<String>) {
    if lower.contains("edg/") {
        return ("Microsoft Edge".into(), extract_version_after(ua, "Edg/"));
    }
    if lower.contains("edga/") {
        return ("Microsoft Edge".into(), extract_version_after(ua, "EdgA/"));
    }
    if lower.contains("edgios/") {
        return (
            "Microsoft Edge".into(),
            extract_version_after(ua, "EdgiOS/"),
        );
    }
    if lower.contains("opr/") {
        return ("Opera".into(), extract_version_after(ua, "OPR/"));
    }
    if lower.contains("samsungbrowser/") {
        return (
            "Samsung Internet".into(),
            extract_version_after(ua, "SamsungBrowser/"),
        );
    }
    if lower.contains("firefox/") {
        return ("Firefox".into(), extract_version_after(ua, "Firefox/"));
    }
    if lower.contains("fxios/") {
        return ("Firefox".into(), extract_version_after(ua, "FxiOS/"));
    }
    if lower.contains("crios/") {
        return ("Chrome".into(), extract_version_after(ua, "CriOS/"));
    }
    if lower.contains("chrome/") && !lower.contains("chromium/") {
        return ("Chrome".into(), extract_version_after(ua, "Chrome/"));
    }
    if lower.contains("chromium/") {
        return ("Chromium".into(), extract_version_after(ua, "Chromium/"));
    }
    if lower.contains("safari/") && !lower.contains("chrome/") {
        let ver =
            extract_version_after(ua, "Version/").or_else(|| extract_version_after(ua, "Safari/"));
        return ("Safari".into(), ver);
    }
    if lower.contains("curl/") {
        return ("cURL".into(), extract_version_after(ua, "curl/"));
    }
    ("Unknown".into(), None)
}

fn detect_os(ua: &str, lower: &str) -> (String, Option<String>) {
    if lower.contains("windows nt ") {
        let ver = extract_version_after(ua, "Windows NT ").map(|v| match v.as_str() {
            "10.0" => "10/11".to_string(),
            "6.3" => "8.1".to_string(),
            "6.2" => "8".to_string(),
            "6.1" => "7".to_string(),
            other => other.to_string(),
        });
        return ("Windows".into(), ver);
    }
    if lower.contains("iphone") || lower.contains("ipad") || lower.contains("ipod") {
        let ver = extract_version_after(ua, "OS ");
        return ("iOS".into(), ver);
    }
    if lower.contains("android") {
        let ver = extract_version_after(ua, "Android ");
        return ("Android".into(), ver);
    }
    if lower.contains("cros") {
        return ("ChromeOS".into(), None);
    }
    if lower.contains("mac os x") {
        let ver = extract_version_after(ua, "Mac OS X ");
        return ("macOS".into(), ver);
    }
    if lower.contains("linux") {
        return ("Linux".into(), None);
    }
    ("Unknown".into(), None)
}

fn detect_device(lower: &str) -> String {
    if lower.contains("bot")
        || lower.contains("crawler")
        || lower.contains("spider")
        || lower.contains("headless")
        || lower.contains("curl/")
        || lower.contains("wget/")
    {
        return "bot".to_string();
    }
    if lower.contains("ipad")
        || lower.contains("tablet")
        || (lower.contains("android") && !lower.contains("mobile"))
    {
        return "tablet".to_string();
    }
    if lower.contains("mobile") || lower.contains("iphone") || lower.contains("ipod") {
        return "mobile".to_string();
    }
    if lower.contains("windows")
        || lower.contains("macintosh")
        || lower.contains("mac os x")
        || lower.contains("linux")
        || lower.contains("cros")
    {
        return "desktop".to_string();
    }
    "unknown".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_chrome_macos() {
        let ua = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
        let parsed = parse_user_agent(ua);
        assert_eq!(parsed.browser_name, "Chrome");
        assert_eq!(parsed.browser_version.as_deref(), Some("131.0.0.0"));
        assert_eq!(parsed.os_name, "macOS");
        assert_eq!(parsed.device_category, "desktop");
    }

    #[test]
    fn parses_mobile_safari_ios() {
        let ua = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
        let parsed = parse_user_agent(ua);
        assert_eq!(parsed.browser_name, "Safari");
        assert_eq!(parsed.os_name, "iOS");
        assert_eq!(parsed.device_category, "mobile");
    }
}
