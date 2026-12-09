use objc2::{
    define_class, msg_send, rc::Retained, runtime::ProtocolObject, DefinedClass, MainThreadOnly,
};
use objc2_app_kit::NSView;
use objc2_foundation::{
    MainThreadMarker, NSError, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
    NSURLRequest, NSURL,
};
use objc2_web_kit::{
    WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap, sync::Mutex};
use tauri::{AppHandle, Emitter, Manager, Url, Webview};

use crate::workspace::WorkspaceStore;

#[derive(Default)]
pub(super) struct BrowserRequests(Mutex<Vec<String>>);

#[derive(Deserialize)]
pub(super) struct Bounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BrowserState {
    url: String,
    loading: bool,
    can_go_back: bool,
    can_go_forward: bool,
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(super) enum Action {
    Navigate { url: String },
    Back,
    Forward,
    Reload,
    Stop,
}

#[derive(Default)]
struct Navigation {
    requested: String,
    error: Option<String>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<Navigation>]
    struct BrowserDelegate;

    unsafe impl NSObjectProtocol for BrowserDelegate {}

    unsafe impl WKNavigationDelegate for BrowserDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            view: &WKWebView,
            action: &WKNavigationAction,
            handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            unsafe {
                let frame = action.targetFrame();
                let request = action.request();
                let address = request.URL().and_then(|url| url.absoluteString())
                    .and_then(|url| Url::parse(&url.to_string()).ok());
                if frame.as_ref().is_some_and(|frame| !frame.isMainFrame()) {
                    let allow = address.is_some_and(|url| matches!(url.scheme(),
                        "http" | "https" | "about" | "data" | "blob"));
                    handler.call((if allow { WKNavigationActionPolicy::Allow }
                        else { WKNavigationActionPolicy::Cancel },));
                    return;
                }
                let Some(address) = address.filter(is_web_url) else {
                    handler.call((WKNavigationActionPolicy::Cancel,));
                    return;
                };

                if frame.is_none() {
                    handler.call((WKNavigationActionPolicy::Cancel,));
                    view.loadRequest(&request);
                    return;
                }

                *self.ivars().borrow_mut() = Navigation { requested: address.into(), error: None };
                handler.call((WKNavigationActionPolicy::Allow,));
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn provisional_failed(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed_after_commit(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_terminated(&self, _: &WKWebView) {
            self.ivars().borrow_mut().error = Some("The page stopped responding.".into());
        }
    }
);

impl BrowserDelegate {
    fn failed(&self, error: &NSError) {
        // WebKit reports cancellation when a user stops or replaces a navigation.
        if !(error.code() == -999 && error.domain().to_string() == "NSURLErrorDomain") {
            self.ivars().borrow_mut().error = Some(error.localizedDescription().to_string());
        }
    }
}

struct Browser {
    view: Retained<WKWebView>,
    delegate: Retained<BrowserDelegate>,
}

impl Browser {
    fn new(parent: &NSView, mtm: MainThreadMarker) -> Self {
        let delegate = mtm.alloc::<BrowserDelegate>().set_ivars(RefCell::default());
        let delegate: Retained<BrowserDelegate> = unsafe { msg_send![super(delegate), init] };
        let configuration = unsafe { WKWebViewConfiguration::new(mtm) };
        // Give pages their own data store and no Comarchy message handlers or injected scripts.
        unsafe {
            configuration.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm))
        };
        let view = unsafe {
            WKWebView::initWithFrame_configuration(mtm.alloc(), NSRect::ZERO, &configuration)
        };
        view.setHidden(true);
        unsafe { view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        parent.addSubview(&view);
        Self { view, delegate }
    }

    fn current_url(&self) -> Option<String> {
        unsafe { self.view.URL() }
            .and_then(|url| url.absoluteString())
            .map(|url| url.to_string())
    }

    fn can_restore_page(&self, navigation: &Navigation) -> bool {
        navigation.error.is_some()
            && self
                .current_url()
                .is_some_and(|url| url != navigation.requested)
    }

    fn state(&self) -> BrowserState {
        let navigation = self.delegate.ivars().borrow();
        unsafe {
            let loading = self.view.isLoading();
            let url = if loading || navigation.error.is_some() {
                navigation.requested.clone()
            } else {
                self.current_url()
                    .unwrap_or_else(|| navigation.requested.clone())
            };
            BrowserState {
                url,
                loading,
                can_go_back: self.can_restore_page(&navigation) || self.view.canGoBack(),
                can_go_forward: self.view.canGoForward(),
                error: navigation.error.clone(),
            }
        }
    }

    fn navigate(&self, url: &str) -> Result<(), String> {
        let ns_url =
            NSURL::URLWithString(&NSString::from_str(url)).ok_or("Enter a valid web address.")?;
        *self.delegate.ivars().borrow_mut() = Navigation {
            requested: url.into(),
            error: None,
        };
        unsafe {
            self.view
                .loadRequest(&NSURLRequest::requestWithURL(&ns_url))
        };
        Ok(())
    }

    fn act(&self, action: Action) -> Result<(), String> {
        match action {
            Action::Navigate { url } => return self.navigate(web_url(&url)?.as_str()),
            Action::Reload => {
                let retry = {
                    let navigation = self.delegate.ivars().borrow();
                    (navigation.error.is_some() || self.current_url().is_none())
                        .then(|| navigation.requested.clone())
                        .filter(|url| !url.is_empty())
                };
                if let Some(url) = retry {
                    return self.navigate(&url);
                }
                unsafe { self.view.reload() };
            }
            Action::Back => {
                let mut navigation = self.delegate.ivars().borrow_mut();
                if self.can_restore_page(&navigation) {
                    navigation.error = None;
                } else {
                    drop(navigation);
                    unsafe { self.view.goBack() };
                }
            }
            Action::Forward => {
                unsafe { self.view.goForward() };
            }
            Action::Stop => unsafe { self.view.stopLoading() },
        }
        Ok(())
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        unsafe { self.view.setNavigationDelegate(None) };
        self.view.removeFromSuperview();
    }
}

thread_local! {
    static BROWSERS: RefCell<BTreeMap<String, Browser>> = const { RefCell::new(BTreeMap::new()) };
}

pub(super) fn close() {
    BROWSERS.with(|browsers| browsers.borrow_mut().clear());
}

fn is_web_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
}

pub(super) fn web_url(input: &str) -> Result<Url, String> {
    let input = input.trim();
    let authority = input.split(['/', '?', '#']).next().unwrap_or_default();
    let has_scheme = authority.split_once(':').is_some_and(|(head, tail)| {
        let host_with_port = (head.contains('.') || head.eq_ignore_ascii_case("localhost"))
            && !tail.is_empty()
            && tail.bytes().all(|byte| byte.is_ascii_digit());
        !host_with_port && !authority.starts_with('[')
    });
    let url = if has_scheme {
        Url::parse(input)
    } else {
        let mut url = Url::parse(&format!("https://{input}"));
        if let Ok(url) = &mut url {
            let loopback = url.host_str() == Some("localhost")
                || url.host_str() == Some("[::1]")
                || url
                    .host_str()
                    .and_then(|host| host.parse::<std::net::Ipv4Addr>().ok())
                    .is_some_and(|host| host.is_loopback());
            if loopback {
                return Url::parse(&format!("http://{input}"))
                    .ok()
                    .filter(is_web_url)
                    .ok_or_else(|| "Enter a valid HTTP or HTTPS address.".into());
            }
        }
        url
    };
    url.ok()
        .filter(is_web_url)
        .ok_or_else(|| "Enter a valid HTTP or HTTPS address.".into())
}

async fn on_browser<T: Send + 'static>(
    webview: Webview,
    id: String,
    create: bool,
    operation: impl FnOnce(Option<&Browser>, &NSView, &NSView) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if webview.label() != "main" {
        return Err("The browser is available in the workspace window.".into());
    }
    let app = webview.app_handle().clone();
    let (send, receive) = tokio::sync::oneshot::channel();
    webview
        .with_webview(move |native| {
            let result = (|| {
                let mtm = MainThreadMarker::new()
                    .ok_or("The browser could not reach the main window.")?;
                // Tauri exposes the live macOS WKWebView while this main-thread callback runs.
                let main = unsafe { &*native.inner().cast::<WKWebView>() };
                let parent = unsafe { main.superview() }
                    .ok_or("The browser could not reach the main window.")?;
                BROWSERS.with(|browsers| {
                    let mut browsers = browsers.borrow_mut();
                    let exists = |id: &str| {
                        id.is_empty()
                            || app.state::<WorkspaceStore>().read(|config| {
                                config.sessions.iter().any(|session| session.id == id)
                            })
                    };
                    browsers.retain(|id, _| exists(id));
                    if create {
                        if !exists(&id) {
                            return Err("This session is closed.".into());
                        }
                        browsers
                            .entry(id.clone())
                            .or_insert_with(|| Browser::new(&parent, mtm));
                    }
                    operation(browsers.get(&id), main, &parent)
                })
            })();
            let _ = send.send(result);
        })
        .map_err(|error| error.to_string())?;
    receive
        .await
        .map_err(|_| "The browser window closed.".to_string())?
}

#[tauri::command]
pub(super) async fn browser_viewport(
    webview: Webview,
    id: String,
    bounds: Option<Bounds>,
) -> Result<BrowserState, String> {
    on_browser(
        webview,
        id,
        bounds.is_some(),
        move |browser, main, parent| {
            let Some(browser) = browser else {
                return Ok(BrowserState::default());
            };
            let state = browser.state();
            let frame = bounds
                .filter(|_| state.error.is_none() && !state.url.is_empty())
                .and_then(|bounds| {
                    let frame = main.frame();
                    let left = bounds.x.max(0.);
                    let top = bounds.y.max(0.);
                    let right = (bounds.x + bounds.width).min(frame.size.width);
                    let bottom = (bounds.y + bounds.height).min(frame.size.height);
                    (right > left && bottom > top).then(|| {
                        NSRect::new(
                            NSPoint::new(
                                frame.origin.x + left,
                                frame.origin.y
                                    + if parent.isFlipped() {
                                        top
                                    } else {
                                        frame.size.height - bottom
                                    },
                            ),
                            NSSize::new(right - left, bottom - top),
                        )
                    })
                });
            if let Some(frame) = frame {
                if browser.view.frame() != frame {
                    browser.view.setFrame(frame);
                }
            }
            browser.view.setHidden(frame.is_none());
            Ok(state)
        },
    )
    .await
}

#[tauri::command]
pub(super) async fn browser_action(
    webview: Webview,
    id: String,
    action: Action,
) -> Result<(), String> {
    on_browser(webview, id, true, move |browser, _, _| {
        browser.ok_or("Open the browser first.")?.act(action)
    })
    .await
}

pub(super) async fn open_from_cli(app: &AppHandle, id: String, url: Url) -> Result<(), String> {
    let main = app
        .get_webview_window("main")
        .ok_or("Open the workspace window first.")?;
    on_browser(
        main.as_ref().clone(),
        id.clone(),
        true,
        move |browser, _, _| {
            browser
                .ok_or("Open the browser first.")?
                .navigate(url.as_str())
        },
    )
    .await?;
    app.state::<BrowserRequests>().0.lock().unwrap().push(id);
    app.emit("browser-requested", ())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(super) fn take_browser_requests(requests: tauri::State<'_, BrowserRequests>) -> Vec<String> {
    std::mem::take(&mut *requests.0.lock().unwrap())
}

#[cfg(test)]
mod tests {
    use super::web_url;

    #[test]
    fn accepts_local_and_public_addresses_and_rejects_other_schemes() {
        for (input, expected) in [
            ("localhost:5173/app", "http://localhost:5173/app"),
            ("127.0.0.1:3000", "http://127.0.0.1:3000/"),
            ("[::1]:8080", "http://[::1]:8080/"),
            ("example.com/path", "https://example.com/path"),
            ("http://example.com:8000", "http://example.com:8000/"),
            ("https://localhost", "https://localhost/"),
        ] {
            assert_eq!(web_url(input).unwrap().as_str(), expected);
        }
        for input in [
            "",
            "file:///tmp/test",
            "javascript:alert(1)",
            "tel:123",
            "https://user:pass@example.com",
        ] {
            assert!(web_url(input).is_err(), "{input}");
        }
    }
}
