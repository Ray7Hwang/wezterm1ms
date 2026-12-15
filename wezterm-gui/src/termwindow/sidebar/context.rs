//! What the sidebar knows of the pane it works on, the active pane of the
//! window: which tab and pane it is, its environment (the commands view
//! puts the groups for it first), its directory or program, and the host
//! the hosts view connected it to. The bar at the top of the commands and
//! hosts views shows it, so that it is clear where a command will go.

use super::Kit;
use super::SidebarItem;
use crate::termwindow::box_model::*;
use crate::termwindow::UIItemType;
use config::Dimension;
use mux::pane::{CachePolicy, Pane, PaneId};
use std::sync::Arc;
use window::color::LinearRgba;
use window::RectF;

#[derive(Debug, Clone, Default, Hash, PartialEq, Eq)]
pub(super) struct PaneContext {
    pub pane_id: Option<PaneId>,
    /// From 1, as on the tab bar
    pub tab: usize,
    pub pane: usize,
    pub panes: usize,
    /// linux, gitbash, pwsh or macos
    pub env: &'static str,
    pub cwd: String,
    /// The program in front when it is no shell, such as vim or claude
    pub program: String,
    /// The name of the host the hosts view connected the pane to, and
    /// user@address
    pub host: Option<(String, String)>,
}

pub(super) fn env_label(env: &str) -> &'static str {
    match env {
        "linux" => "Linux",
        "gitbash" => "Git Bash",
        "pwsh" => "PowerShell",
        "macos" => "macOS",
        _ => "通用",
    }
}

/// The environment of the computer WezTerm runs on
fn local_env() -> &'static str {
    if cfg!(windows) {
        "gitbash"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

pub(super) fn base_name(path: &str) -> String {
    let base = path
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    base.strip_suffix(".exe")
        .unwrap_or(&base)
        .trim_start_matches('-')
        .to_string()
}

pub(super) const SHELLS: &[&str] = &[
    "bash", "sh", "zsh", "fish", "nu", "pwsh", "powershell", "cmd", "dash", "ash",
];

/// The environment of a pane without the Lua config's help: a pane of a
/// remote domain, or with ssh or wsl in front, is linux; PowerShell in
/// front is pwsh; otherwise it is the computer's own
pub(super) fn pane_env(pane: &Arc<dyn Pane>, process: &str) -> &'static str {
    let domain = mux::Mux::try_get()
        .and_then(|mux| mux.get_domain(pane.domain_id()))
        .map(|d| d.domain_name().to_string())
        .unwrap_or_default();
    let base = base_name(process);
    if (!domain.is_empty() && domain != "local") || base.starts_with("ssh") || base == "wsl" {
        "linux"
    } else if base.starts_with("pwsh") || base.starts_with("powershell") {
        "pwsh"
    } else {
        local_env()
    }
}

/// The host OS of hosts.json as an environment
pub(super) fn os_env(os: &str) -> &'static str {
    match os {
        "windows" => "pwsh",
        "osx" | "macos" => "macos",
        _ => "linux",
    }
}

impl crate::TermWindow {
    pub(super) fn sidebar_pane_context(&self) -> PaneContext {
        let mux = match mux::Mux::try_get() {
            Some(mux) => mux,
            None => return PaneContext::default(),
        };
        let pane = match self.get_active_pane_no_overlay() {
            Some(pane) => pane,
            None => return PaneContext::default(),
        };
        let pane_id = pane.pane_id();
        let tab = mux
            .get_window(self.mux_window_id)
            .map(|w| w.get_active_tab_idx() + 1)
            .unwrap_or(1);
        let (index, panes) = match mux.get_active_tab_for_window(self.mux_window_id) {
            Some(tab) => {
                let panes = tab.iter_panes();
                let index = panes
                    .iter()
                    .position(|p| p.pane.pane_id() == pane_id)
                    .map(|i| i + 1)
                    .unwrap_or(1);
                (index, panes.len())
            }
            None => (1, 1),
        };
        let process = pane
            .get_foreground_process_name(CachePolicy::AllowStale)
            .unwrap_or_default();
        let host = super::hosts::connected_host(pane_id);
        let env = match &host {
            Some(h) => os_env(&h.os),
            None => pane_env(&pane, &process),
        };
        let mut cwd = pane
            .get_current_working_dir(CachePolicy::AllowStale)
            .map(|url| {
                percent_decode(url.path())
            })
            .unwrap_or_default();
        if cfg!(windows) && cwd.len() > 2 && cwd.as_bytes()[0] == b'/' && cwd.as_bytes()[2] == b':'
        {
            cwd.remove(0);
        }
        let home = config::HOME_DIR.to_string_lossy().replace('\\', "/");
        if host.is_none() && !home.is_empty() {
            let same = cwd
                .get(..home.len())
                .map_or(false, |head| head.eq_ignore_ascii_case(&home));
            match cwd.get(home.len()..) {
                Some(rest) if same && (rest.is_empty() || rest.starts_with('/')) => {
                    cwd = format!("~{rest}");
                }
                _ => {}
            }
        }
        let base = base_name(&process);
        let program = if base.is_empty()
            || SHELLS.contains(&base.as_str())
            || base.starts_with("ssh")
            || base == "wsl"
        {
            String::new()
        } else {
            base
        };
        PaneContext {
            pane_id: Some(pane_id),
            tab,
            pane: index,
            panes,
            env,
            cwd,
            program,
            host: host.map(|h| {
                let target = if h.user.is_empty() {
                    h.address.clone()
                } else {
                    format!("{}@{}", h.user, h.address)
                };
                (h.name, target)
            }),
        }
    }

    /// The bar of the pane the sidebar works on
    pub(super) fn build_context_bar(
        &mut self,
        kit: &Kit,
        rect: RectF,
        item: SidebarItem,
    ) -> anyhow::Result<Vec<ComputedElement>> {
        let ctx = self.file_sidebar.context.clone();
        let colors = kit.colors.clone();
        let cell_height = kit.cell_height();
        let mut out = vec![];
        let bg = super::mix(colors.bg, colors.text, 0.045);
        out.push(kit.layout(
            self,
            &super::field::rounded(kit, &rect, bg, kit.px(6.))
                .item_type(UIItemType::Sidebar(item)),
            rect,
        )?);
        if ctx.pane_id.is_none() {
            return Ok(out);
        }
        let place = if ctx.panes > 1 {
            format!("標籤 {} · 窗格 {}/{}", ctx.tab, ctx.pane, ctx.panes)
        } else {
            format!("標籤 {}", ctx.tab)
        };
        let detail = match &ctx.host {
            Some((name, target)) => format!("{name} · {target}"),
            None if !ctx.program.is_empty() => {
                format!("{} · 執行 {}", env_label(ctx.env), ctx.program)
            }
            None if !ctx.cwd.is_empty() => format!("{} · {}", env_label(ctx.env), ctx.cwd),
            None => env_label(ctx.env).to_string(),
        };
        let dot_color = if ctx.host.is_some() {
            colors.ansi[10]
        } else {
            colors.accent
        };
        let text_colors = |c: LinearRgba| ElementColors {
            border: BorderColor::default(),
            bg: LinearRgba::TRANSPARENT.into(),
            text: c.into(),
        };
        let dot = kit.px(6.);
        let left = rect.min_x() + kit.px(9.);
        let y = rect.min_y() + ((rect.height() - cell_height) / 2.).floor();
        let dot_rect = euclid::rect(
            left,
            rect.min_y() + ((rect.height() - dot) / 2.).round(),
            dot,
            dot,
        );
        out.push(kit.layout(self, &kit.icon(super::icons::DOT, dot, dot_color), dot_rect)?);
        let x = dot_rect.max_x() + kit.px(7.);
        let place_width = self.sidebar_measure(kit, &place);
        out.push(kit.layout(
            self,
            &Element::new(&kit.font, ElementContent::Text(place)).colors(text_colors(colors.bright)),
            euclid::rect(x, y, place_width + kit.px(2.), cell_height),
        )?);
        let x = x + place_width + kit.px(10.);
        let width = (rect.max_x() - kit.px(8.) - x).max(0.);
        let mut detail = Element::new(&kit.font, ElementContent::Text(detail))
            .max_width(Some(Dimension::Pixels(width)))
            .colors(text_colors(colors.dim));
        detail.ellipsis = true;
        out.push(kit.layout(self, &detail, euclid::rect(x, y, width + kit.px(2.), cell_height))?);
        Ok(out)
    }
}

/// %20 and the like in the path of a file:// URL
pub(super) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
