use core_foundation::{
    array::CFArray,
    base::{CFType, TCFType},
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::CFString,
};
use std::{env, ffi::c_void, net::Ipv6Addr, ptr};

#[link(name = "SystemConfiguration", kind = "framework")]
extern "C" {
    fn SCDynamicStoreCopyProxies(store: *const c_void) -> CFDictionaryRef;
}

type Settings = CFDictionary<CFString, CFType>;

pub(crate) fn environment(has_override: impl Fn(&str) -> bool) -> Vec<(&'static str, String)> {
    // Read the current settings for each launch so a running app sees network changes.
    let settings = unsafe {
        let settings = SCDynamicStoreCopyProxies(ptr::null());
        if settings.is_null() {
            return Vec::new();
        }
        Settings::wrap_under_create_rule(settings)
    };
    child_environment(&settings, |name| {
        has_override(name) || env::var_os(name).is_some()
    })
}

fn child_environment(
    settings: &Settings,
    is_set: impl Fn(&str) -> bool,
) -> Vec<(&'static str, String)> {
    let mut variables = Vec::new();
    if is_set("all_proxy") || is_set("ALL_PROXY") {
        return variables;
    }
    if !is_set("http_proxy") {
        variables.extend(proxy_url(settings, "HTTP").map(|url| ("http_proxy", url)));
    }
    if !is_set("https_proxy") && !is_set("HTTPS_PROXY") {
        variables.extend(proxy_url(settings, "HTTPS").map(|url| ("HTTPS_PROXY", url)));
    }
    if !variables.is_empty() && !is_set("no_proxy") && !is_set("NO_PROXY") {
        let exceptions = settings
            .find(CFString::new("ExceptionsList"))
            .and_then(|value| value.downcast::<CFArray>())
            .map(|exceptions| {
                let exceptions = unsafe {
                    CFArray::<CFType>::wrap_under_get_rule(exceptions.as_concrete_TypeRef())
                };
                exceptions
                    .iter()
                    .filter_map(|value| value.downcast::<CFString>())
                    .map(|value| value.to_string())
                    .filter_map(|value| {
                        let value = value.trim();
                        let value = value.strip_prefix("*.").unwrap_or(value);
                        (!value.is_empty()
                            && !value.contains(['<', '>', '?', ','])
                            && (value == "*" || !value.contains('*')))
                        .then(|| value.to_owned())
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .filter(|exceptions| !exceptions.is_empty());
        variables.extend(exceptions.map(|exceptions| ("NO_PROXY", exceptions)));
    }
    variables
}

fn proxy_url(settings: &Settings, protocol: &str) -> Option<String> {
    let number = |suffix| {
        settings
            .find(CFString::new(&format!("{protocol}{suffix}")))?
            .downcast::<CFNumber>()?
            .to_i64()
    };
    if number("Enable") != Some(1) {
        return None;
    }
    let host = settings
        .find(CFString::new(&format!("{protocol}Proxy")))?
        .downcast::<CFString>()?
        .to_string();
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    let port = u16::try_from(number("Port")?)
        .ok()
        .filter(|port| *port != 0)?;
    if host.parse::<Ipv6Addr>().is_ok() {
        return Some(format!("http://[{host}]:{port}"));
    }
    if host.is_empty()
        || !host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
    {
        return None;
    }
    // The HTTPS setting selects destinations. The proxy itself accepts HTTP CONNECT.
    Some(format!("http://{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_proxy_settings_only_fill_missing_environment_variables() {
        let exceptions = ["localhost", "*.local", "192.168.0.0/16", "<local>"].map(CFString::new);
        let settings = Settings::from_CFType_pairs(&[
            (CFString::new("HTTPEnable"), CFNumber::from(1).as_CFType()),
            (
                CFString::new("HTTPProxy"),
                CFString::new("127.0.0.1").as_CFType(),
            ),
            (CFString::new("HTTPPort"), CFNumber::from(7897).as_CFType()),
            (CFString::new("HTTPSEnable"), CFNumber::from(1).as_CFType()),
            (
                CFString::new("HTTPSProxy"),
                CFString::new("::1").as_CFType(),
            ),
            (CFString::new("HTTPSPort"), CFNumber::from(7898).as_CFType()),
            (
                CFString::new("ExceptionsList"),
                CFArray::from_CFTypes(&exceptions).as_CFType(),
            ),
        ]);
        assert_eq!(
            child_environment(&settings, |_| false),
            [
                ("http_proxy", "http://127.0.0.1:7897".into()),
                ("HTTPS_PROXY", "http://[::1]:7898".into()),
                ("NO_PROXY", "localhost,local,192.168.0.0/16".into()),
            ]
        );
        assert_eq!(
            child_environment(&settings, |name| ["https_proxy", "NO_PROXY"]
                .contains(&name)),
            [("http_proxy", "http://127.0.0.1:7897".into())]
        );
        assert!(child_environment(&settings, |name| name == "ALL_PROXY").is_empty());
    }

    #[test]
    fn disabled_or_incomplete_proxy_settings_are_ignored() {
        let settings = Settings::from_CFType_pairs(&[
            (CFString::new("HTTPEnable"), CFNumber::from(0).as_CFType()),
            (
                CFString::new("HTTPProxy"),
                CFString::new("127.0.0.1").as_CFType(),
            ),
            (CFString::new("HTTPPort"), CFNumber::from(7897).as_CFType()),
            (CFString::new("HTTPSEnable"), CFNumber::from(1).as_CFType()),
            (
                CFString::new("HTTPSProxy"),
                CFString::new("127.0.0.1").as_CFType(),
            ),
        ]);
        assert!(child_environment(&settings, |_| false).is_empty());
    }
}
