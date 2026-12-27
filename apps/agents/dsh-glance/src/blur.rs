//! 自持毛玻璃：窗口自己向合成器请求背景模糊，不依赖用户给合成器写规则。
//! GTK >= 4.24 走原生 CSS `backdrop-filter`；更低版本经 ext-background-effect-v1 协议请求，
//! 协议不可用时退回纯半透明。

use gtk4::gdk;
#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
use gtk4::prelude::*;
#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
use std::cell::RefCell;
#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
use std::rc::Rc;

/// GTK 开始原生支持 `backdrop-filter` 的次版本号。
const CSS_BLUR_MINOR: u32 = 24;

/// 当前构建产物是否使用 GTK 原生 CSS 模糊分支。
pub fn css_native() -> bool {
    cfg!(gtk_blur_css)
}

/// 写进组件样式表的模糊声明；后端不支持时为空，组件只剩半透明底色。
pub fn css(radius: u32) -> String {
    if css_native() {
        format!("backdrop-filter: blur({radius}px);")
    } else {
        String::new()
    }
}

/// 启动日志用：本进程走哪条模糊路径，以及当前显示服务器上它此刻是否可用。
pub fn describe(display: Option<&gdk::Display>) -> String {
    let version = format!(
        "{}.{}.{}",
        gtk4::major_version(),
        gtk4::minor_version(),
        gtk4::micro_version()
    );
    let path = if cfg!(gtk_blur_css) {
        format!("CSS backdrop-filter (GTK {version})")
    } else if cfg!(feature = "blur-fallback") {
        format!("Wayland ext-background-effect-v1 (GTK {version} < 4.{CSS_BLUR_MINOR})")
    } else {
        format!("none (GTK {version} < 4.{CSS_BLUR_MINOR}, built without blur-fallback)")
    };
    #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
    {
        let state = match display {
            Some(display) => match wayland::availability(display) {
                Ok(()) => "compositor advertises blur",
                Err(reason) => {
                    return format!(
                    "blur backend: {path}; unavailable: {reason}; windows stay plain translucent"
                )
                }
            },
            None => "no display open yet",
        };
        format!("blur backend: {path}; {state}")
    }
    #[cfg(not(all(feature = "blur-fallback", not(gtk_blur_css))))]
    {
        let _ = display;
        format!("blur backend: {path}")
    }
}

/// 与 GTK 共用一条 Wayland 连接的最小 libwayland-client 绑定；只在 GTK < 4.24 时编译。
#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
mod wayland;

/// 已交给模糊后端的窗口；句柄须与窗口活得一样久。
#[derive(Debug)]
pub enum Blur {
    /// 由样式表里的 [`css`] 提供，运行时无事可做。
    Stylesheet,
    /// 每次映射都向合成器确认模糊；未映射或请求被拒时为空。
    #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
    Protocol(Protocol),
    /// 这个 GTK 既没有 CSS 模糊，也没编译协议回退。
    #[cfg(not(gtk_blur_css))]
    Unavailable,
}

/// 协议路径：挂在窗口上的信号处理器与当前生效的请求。
#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
#[derive(Debug)]
pub struct Protocol {
    window: glib::WeakRef<gtk4::Window>,
    effect: Rc<RefCell<Option<Rc<wayland::Effect>>>>,
    handlers: Option<[glib::SignalHandlerId; 2]>,
}

#[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
impl Drop for Protocol {
    fn drop(&mut self) {
        if let Some(window) = self.window.upgrade() {
            if let Some(handlers) = self.handlers.take() {
                for handler in handlers {
                    window.disconnect(handler);
                }
            }
        }
        self.effect.borrow_mut().take();
    }
}

/// 让窗口背景获得模糊。样式表负责写上 [`css`]，其余由这里完成。
///
/// 每个窗口只应调用一次：ext-background-effect-v1 不允许同一 surface 创建第二个
/// background effect，重复 attach 会触发协议错误并断开整条 GDK Wayland 连接。
pub fn attach(window: &gtk4::Window) -> Blur {
    #[cfg(gtk_blur_css)]
    {
        let _ = window;
        return Blur::Stylesheet;
    }
    #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
    {
        let effect = Rc::new(RefCell::new(None));
        // 模糊区域是双缓冲状态，要随 GDK 映射时的首次 wl_surface.commit 一起应用；
        // realize 时 surface 尚未映射，GDK 不会提交它。
        let on_map = {
            let effect = effect.clone();
            window.connect_map(move |window| {
                wayland::request(window, &effect);
            })
        };
        let on_unrealize = {
            let effect = effect.clone();
            // unrealize 会销毁 wl_surface；随之归还对应的协议对象，下一次 map 重新协商。
            window.connect_unrealize(move |_| {
                effect.borrow_mut().take();
            })
        };
        if window.is_mapped() {
            wayland::request(window, &effect);
        }
        Blur::Protocol(Protocol {
            window: window.downgrade(),
            effect,
            handlers: Some([on_map, on_unrealize]),
        })
    }
    #[cfg(all(not(feature = "blur-fallback"), not(gtk_blur_css)))]
    {
        let _ = window;
        log::info!(
            "blur unavailable: no blur backend for this GTK; falling back to plain translucency"
        );
        Blur::Unavailable
    }
}

impl Blur {
    /// 背景模糊此刻是否生效。
    pub fn is_active(&self) -> bool {
        match self {
            Blur::Stylesheet => true,
            #[cfg(all(feature = "blur-fallback", not(gtk_blur_css)))]
            Blur::Protocol(protocol) => protocol.effect.borrow().is_some(),
            #[cfg(not(gtk_blur_css))]
            Blur::Unavailable => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 不支持的 GTK 上绝不能把 backdrop-filter 写进样式表，否则整条规则都会被丢弃。
    #[test]
    fn the_stylesheet_declaration_follows_the_requested_radius_or_is_omitted() {
        if css_native() {
            assert_eq!(css(20), "backdrop-filter: blur(20px);");
            assert!(describe(None).starts_with("blur backend: CSS backdrop-filter"));
        } else {
            assert_eq!(css(20), "");
            assert!(!describe(None).starts_with("blur backend: CSS backdrop-filter"));
        }
    }
}
