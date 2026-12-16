//! The hosts view: the servers kept in `hosts.json`, in groups, to log in
//! to with ssh. Connecting opens a new tab running ssh, titled with the
//! host's name; its buttons also split the pane or type the ssh command
//! into it. The password, or the passphrase of the private key, is typed
//! when ssh asks for it, once. The view remembers which panes it
//! connected to which host: such a host shows the tab it is in, a double
//! click goes to it, and the bar of the pane shows the host.

use super::form::{FieldKind, Form, FormField};
use super::icons::*;
use super::list::{matches, FormItem, ListItem, ListSpec, ListState, Row};
use super::store::{self, Host};
use super::{Focus, Kit, SidebarItem};
use crate::spawn::SpawnWhere;
use crate::termwindow::box_model::ComputedElement;
use config::keyassignment::{SpawnCommand, SpawnTabDomain};
use config::{t, tf, TermConfig};
use mux::pane::{CachePolicy, Pane, PaneId};
use mux::tab::{SplitDirection, SplitRequest, SplitSize};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use window::{CursorIcon, MouseEvent, MouseEventKind as WMEK, MousePress, RectF, WindowOps};

/// The systems of hosts; the first one, not known, is named by os_label
const OSES: &[(&str, &str)] = &[
    ("", ""),
    ("debian", "Debian"),
    ("ubuntu", "Ubuntu"),
    ("alpine", "Alpine"),
    ("osx", "macOS"),
    ("windows", "Windows"),
];
fn os_label(label: &'static str) -> &'static str {
    if label.is_empty() {
        t!("Unknown", "未知", "未知")
    } else {
        label
    }
}
const DOUBLE_CLICK: Duration = Duration::from_millis(450);
/// How long the password is waited for
const LOGIN_WAIT: Duration = Duration::from_secs(40);
const LOGIN_POLL: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct HostsView {
    pub list: ListState,
    pub form: Option<Form>,
}

impl HostsView {
    pub fn hash_state<H: Hasher>(&self, h: &mut H) {
        self.list.hash_state(h);
        self.form.hash(h);
    }
}

struct Connection {
    host: Host,
    /// ssh was typed into a shell that was there: connected while ssh is
    /// in front
    in_place: bool,
    /// Windows: the ssh typed in, its pid and start time, found by its
    /// command line, and whether it still runs; `find_typed_ssh` watches
    /// it. The pane's processes may not show it: Git Bash starts it
    /// through a process that is gone at once, so it is in front for
    /// nobody
    ssh: Option<(u32, u64, bool)>,
}

/// Whether ssh is still running in a pane it was typed into
fn in_place_alive(pane: &Arc<dyn Pane>, c: &Connection) -> bool {
    if is_ssh(pane) {
        return true;
    }
    c.ssh.map_or(false, |(_, _, alive)| alive)
}

/// Windows: finds the ssh that was typed into a pane, a new ssh.exe with
/// the destination on its command line, keeps it with the connection,
/// and shows the end of the connection when it exits
#[cfg(windows)]
fn find_typed_ssh(pane_id: PaneId, destination: String, window: Option<::window::Window>) {
    let before: std::collections::HashSet<u32> =
        procinfo::LocalProcessInfo::pids_named("ssh.exe").into_iter().collect();
    promise::spawn::spawn(async move {
        let started = Instant::now();
        while started.elapsed() < LOGIN_WAIT {
            smol::Timer::after(Duration::from_millis(400)).await;
            for pid in procinfo::LocalProcessInfo::pids_named("ssh.exe") {
                if before.contains(&pid) {
                    continue;
                }
                let info = match procinfo::LocalProcessInfo::with_root_pid(pid) {
                    Some(info) => info,
                    None => continue,
                };
                if !info.argv.iter().any(|arg| *arg == destination) {
                    continue;
                }
                let start = info.start_time;
                if !set_typed_ssh(pane_id, None, (pid, start, true)) {
                    return;
                }
                if let Some(window) = &window {
                    window.invalidate();
                }
                loop {
                    smol::Timer::after(Duration::from_secs(1)).await;
                    let running = procinfo::LocalProcessInfo::with_root_pid(pid)
                        .map_or(false, |info| info.start_time == start);
                    if running {
                        continue;
                    }
                    if set_typed_ssh(pane_id, Some((pid, start)), (pid, start, false)) {
                        if let Some(window) = &window {
                            window.invalidate();
                        }
                    }
                    return;
                }
            }
        }
    })
    .detach();
}

/// Sets the typed ssh of a pane's connection, if the pane is still
/// connected in place and its ssh is `was` (pid and start time); false
/// when it is not
#[cfg(windows)]
fn set_typed_ssh(pane_id: PaneId, was: Option<(u32, u64)>, ssh: (u32, u64, bool)) -> bool {
    let mut guard = CONNECTIONS.lock().unwrap();
    match guard.as_mut().and_then(|map| map.get_mut(&pane_id)) {
        Some(c) if c.in_place && c.ssh.map(|(pid, start, _)| (pid, start)) == was => {
            c.ssh = Some(ssh);
            true
        }
        _ => false,
    }
}

/// The panes connected by the hosts view, of all windows
static CONNECTIONS: Mutex<Option<HashMap<PaneId, Connection>>> = Mutex::new(None);

fn connect_pane(pane_id: PaneId, host: &Host, in_place: bool) {
    CONNECTIONS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(
            pane_id,
            Connection {
                host: host.clone(),
                in_place,
                ssh: None,
            },
        );
}

fn is_ssh(pane: &Arc<dyn Pane>) -> bool {
    pane.get_foreground_process_name(CachePolicy::AllowStale)
        .map(|name| {
            name.rsplit(|c| c == '/' || c == '\\')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .starts_with("ssh")
        })
        .unwrap_or(false)
}

/// The connected panes that are still there, with their hosts' ids
fn connections() -> Vec<(PaneId, String)> {
    let mux = match mux::Mux::try_get() {
        Some(mux) => mux,
        None => return vec![],
    };
    let mut guard = CONNECTIONS.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    map.retain(|pane_id, _| mux.get_pane(*pane_id).is_some());
    let mut out: Vec<(PaneId, String)> = map
        .iter()
        .filter_map(|(pane_id, c)| {
            let live = !c.in_place
                || mux
                    .get_pane(*pane_id)
                    .map_or(false, |p| in_place_alive(&p, c));
            live.then(|| (*pane_id, c.host.id.clone()))
        })
        .collect();
    out.sort();
    out
}

/// The host a pane was connected to by the hosts view
pub(super) fn connected_host(pane_id: PaneId) -> Option<Host> {
    let guard = CONNECTIONS.lock().unwrap();
    let c = guard.as_ref()?.get(&pane_id)?;
    if c.in_place {
        let pane = mux::Mux::try_get()?.get_pane(pane_id)?;
        if !in_place_alive(&pane, c) {
            return None;
        }
    }
    Some(c.host.clone())
}

/// Where a pane is: its window and the number of its tab, from 1
fn pane_place(pane_id: PaneId) -> Option<(mux::window::WindowId, usize)> {
    let mux = mux::Mux::try_get()?;
    let (_, window_id, tab_id) = mux.resolve_pane_id(pane_id)?;
    let idx = mux.get_window(window_id)?.get_tab_idx_for_id(tab_id)?;
    Some((window_id, idx + 1))
}

/// Makes a pane the active one of its tab, and the tab the active one of
/// its window
fn activate_pane(pane_id: PaneId) -> bool {
    let mux = match mux::Mux::try_get() {
        Some(mux) => mux,
        None => return false,
    };
    let (pane, (_, window_id, tab_id)) = match (mux.get_pane(pane_id), mux.resolve_pane_id(pane_id))
    {
        (Some(pane), Some(place)) => (pane, place),
        _ => return false,
    };
    {
        let mut window = match mux.get_window_mut(window_id) {
            Some(window) => window,
            None => return false,
        };
        match window.get_tab_idx_for_id(tab_id) {
            Some(idx) => window.remember_and_set_active_tab_idx(idx),
            None => return false,
        }
    }
    match mux.get_tab(tab_id) {
        Some(tab) => {
            tab.set_active_pane(&pane);
            true
        }
        None => false,
    }
}

/// The OS badge: a letter on a color of the palette
fn target(host: &Host) -> String {
    let mut s = if host.user.is_empty() {
        host.address.clone()
    } else {
        format!("{}@{}", host.user, host.address)
    };
    if host.port != 22 {
        s.push_str(&format!(":{}", host.port));
    }
    s
}

fn item(list_item: ListItem) -> SidebarItem {
    SidebarItem::Hosts(list_item)
}

/// The ssh command for a host: the program, then its arguments
fn ssh_argv(config: &config::ConfigHandle, host: &Host) -> Vec<String> {
    let program = config
        .file_sidebar_ssh_program
        .clone()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "ssh".to_string());
    let mut argv = vec![program];
    if host.port != 22 {
        argv.push("-p".to_string());
        argv.push(host.port.to_string());
    }
    if !host.key_file.trim().is_empty() {
        let key = key_path(config, &host.key_file);
        // ssh refuses a private key others can read; on Windows, Git's
        // ssh doesn't look
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(&key) {
                if meta.permissions().mode() & 0o077 != 0 {
                    let _ = std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600));
                }
            }
        }
        argv.push("-i".to_string());
        argv.push(key.to_string_lossy().replace('\\', "/"));
        argv.push("-o".to_string());
        argv.push("IdentitiesOnly=yes".to_string());
    }
    for forward in &host.forwards {
        if !forward.trim().is_empty() {
            argv.push("-L".to_string());
            argv.push(forward.trim().to_string());
        }
    }
    argv.push("-o".to_string());
    argv.push("StrictHostKeyChecking=accept-new".to_string());
    argv.push("-o".to_string());
    argv.push("SendEnv=COLORTERM".to_string());
    argv.push("-o".to_string());
    argv.push("SendEnv=TERM_PROGRAM".to_string());
    argv.push(if host.user.is_empty() {
        host.address.clone()
    } else {
        format!("{}@{}", host.user, host.address)
    });
    argv
}

fn key_path(config: &config::ConfigHandle, key: &str) -> PathBuf {
    let path = PathBuf::from(key.trim());
    if path.is_absolute() {
        path
    } else {
        store::data_dir(config).join(path)
    }
}

/// The ssh command as typed into a shell
fn shell_line(argv: &[String], env: &str) -> String {
    let quote = |s: &str| {
        if !s.is_empty()
            && s
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./:@=,+%".contains(c))
        {
            s.to_string()
        } else {
            format!("'{}'", s.replace('\'', "'\\''"))
        }
    };
    let mut words: Vec<String> = argv.iter().map(|a| quote(a)).collect();
    // PowerShell runs a program in quotes with &
    if env == "pwsh" && words.first().map_or(false, |w| w.starts_with('\'')) {
        words.insert(0, "&".to_string());
    }
    words.join(" ")
}

/// Whether the line the cursor is on is ssh asking for the password:
/// `user@host's password:`, or `Password:` and `(user@host) Password:` of
/// keyboard-interactive; not sudo's `[sudo] password for user:`
fn is_password_prompt(line: &str) -> bool {
    line.ends_with("password:")
        && (line.contains("'s password:") || line == "password:" || line.starts_with('('))
}

fn cursor_text(pane: &Arc<dyn Pane>) -> String {
    let cursor = pane.get_cursor_position();
    let (_, lines) = pane.get_lines(cursor.y..cursor.y + 1);
    lines
        .first()
        .map(|line| line.columns_as_str(0..cursor.x))
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

/// Types the password, or the passphrase of the key, when ssh asks for
/// it in the pane; once each: asked again, it was wrong, and the user
/// takes over. Stops when the pane is gone, or after LOGIN_WAIT.
fn watch_login(pane_id: PaneId, password: String, passphrase: String) {
    if password.is_empty() && passphrase.is_empty() {
        return;
    }
    promise::spawn::spawn(async move {
        let started = Instant::now();
        let mut sent_password = false;
        let mut sent_passphrase = false;
        while started.elapsed() < LOGIN_WAIT {
            smol::Timer::after(LOGIN_POLL).await;
            let pane = match mux::Mux::get().get_pane(pane_id) {
                Some(pane) => pane,
                None => return,
            };
            let line = cursor_text(&pane);
            let secret = if !passphrase.is_empty()
                && line.contains("passphrase for key")
                && line.ends_with(':')
            {
                if sent_passphrase {
                    return;
                }
                sent_passphrase = true;
                &passphrase
            } else if !password.is_empty() && is_password_prompt(&line) {
                if sent_password {
                    return;
                }
                sent_password = true;
                &password
            } else {
                if (password.is_empty() || sent_password)
                    && (passphrase.is_empty() || sent_passphrase)
                {
                    return;
                }
                continue;
            };
            let mut writer = pane.writer();
            if let Err(err) = writer.write_all(format!("{secret}\r").as_bytes()) {
                log::error!("typing the password: {err:#}");
                return;
            }
            drop(writer);
            // Until ssh has taken it, the prompt is still on the line
            smol::Timer::after(Duration::from_millis(700)).await;
        }
    })
    .detach();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    NewTab,
    Split,
    Here,
}


impl crate::TermWindow {
    pub(super) fn hosts_view_refresh(&mut self) {
        let (data, error) = store::hosts(&self.config);
        let colors = self.file_sidebar_colors();
        let current = self.file_sidebar.context.pane_id;
        let connected = connections();
        let my_window = self.mux_window_id;
        let view = &mut self.file_sidebar.hosts;
        let terms = view.list.terms();
        let mut rows = vec![];
        for group in data.group_order() {
            let items: Vec<&Host> = data
                .hosts
                .iter()
                .filter(|h| {
                    h.group == group
                        && matches(
                            &terms,
                            &[&h.name, &h.address, &h.user, &h.group, &h.os],
                        )
                })
                .collect();
            if items.is_empty() {
                continue;
            }
            let live = items
                .iter()
                .filter(|h| connected.iter().any(|(_, id)| *id == h.id))
                .count();
            let open = view.list.is_open(&group, live > 0 || items.len() <= 15);
            rows.push(Row::Section {
                key: group.clone(),
                title: group.clone(),
                count: items.len(),
                open,
                note: String::new(),
            });
            if !open {
                continue;
            }
            for h in items {
                let panes: Vec<PaneId> = connected
                    .iter()
                    .filter(|(_, id)| *id == h.id)
                    .map(|(p, _)| *p)
                    .collect();
                let is_current = current.map_or(false, |c| panes.contains(&c));
                let tag = if is_current {
                    Some((t!("Here", "當前", "当前").to_string(), colors.accent))
                } else if let Some(p) = panes.first() {
                    Some((
                        match pane_place(*p) {
                            Some((w, tab)) if w == my_window => tf!("● Tab {tab}", "● 標籤 {tab}", "● 标签 {tab}"),
                            _ => t!("● Connected", "● 已連線", "● 已连接").to_string(),
                        },
                        colors.ansi[10],
                    ))
                } else {
                    None
                };
                rows.push(Row::Item {
                    id: h.id.clone(),
                    title: h.name.clone(),
                    sub: target(h),
                    tag,
                    actions: vec![(CONNECT, 1), (SPLIT, 2), (TERMINAL, 3), (EDIT, 4)],
                    selected: view.list.selected.as_deref() == Some(h.id.as_str()),
                });
            }
        }
        if let Some(error) = error {
            view.list.message = Some((error, true));
        }
        view.list.set_rows(rows);
    }

    pub(super) fn build_hosts_view(
        &mut self,
        kit: &Kit,
        area: RectF,
    ) -> anyhow::Result<Vec<ComputedElement>> {
        let focus = self.file_sidebar.focus;
        let list = std::mem::take(&mut self.file_sidebar.hosts.list);
        let form = self.file_sidebar.hosts.form.clone();
        let spec = ListSpec {
            header_buttons: vec![(ADD, 1, form.as_ref().map_or(false, |f| f.editing.is_none()))],
            hint: t!("Double-click to connect or go to its tab", "雙擊連線，已連上的會跳過去", "双击连接，已连上的会跳过去").to_string(),
            search_placeholder: t!("Search hosts", "搜尋主機", "搜索主机"),
            search_focused: focus == Some(Focus::Search),
            empty: if list.search.text.trim().is_empty() {
                t!("No hosts yet. Add one with + above", "還沒有主機，點右上角的 + 新增", "还没有主机，点右上角的 + 添加")
            } else {
                t!("Nothing found", "沒有找到", "没有找到")
            },
            item,
        };
        let built = self.build_list(kit, area, &spec, &list, form.is_some());
        self.file_sidebar.hosts.list = list;
        let built = built?;
        self.file_sidebar.hosts.list.max_scroll = built.max_scroll;
        let mut out = built.elements;
        let mut caret = built.caret;
        if let Some(form) = form {
            let field = match focus {
                Some(Focus::Form(i)) => Some(i),
                _ => None,
            };
            let drawn = self.build_form(kit, built.body, &form, field, item)?;
            out.extend(drawn.elements);
            if field.is_some() {
                caret = drawn.caret;
            }
            if let Some(f) = self.file_sidebar.hosts.form.as_mut() {
                f.max_scroll = drawn.max_scroll;
            }
        }
        self.file_sidebar.caret = caret;
        Ok(out)
    }

    /// The menu of a tab: logs in to the host of a tab again, in a new
    /// tab, as the hosts view's own button does
    pub(super) fn host_connect_new_tab(&mut self, id: &str) {
        self.host_connect(id, How::NewTab);
    }

    fn host(&self, id: &str) -> Option<Host> {
        let (data, _) = store::hosts(&self.config);
        data.hosts.into_iter().find(|h| h.id == id)
    }

    fn host_row_id(&self, idx: usize) -> Option<String> {
        match self.file_sidebar.hosts.list.rows.get(idx) {
            Some(Row::Item { id, .. }) => Some(id.clone()),
            _ => None,
        }
    }

    /// Goes to a pane connected to the host, in this window; false if
    /// there is none
    fn host_jump(&mut self, id: &str) -> bool {
        let mine = connections().into_iter().find(|(pane_id, host)| {
            host == id && pane_place(*pane_id).map_or(false, |(w, _)| w == self.mux_window_id)
        });
        match mine {
            Some((pane_id, _)) if activate_pane(pane_id) => {
                self.file_sidebar.hosts.list.message = None;
                self.file_sidebar_blur();
                if let Some(window) = self.window.as_ref() {
                    window.invalidate();
                }
                self.update_title();
                true
            }
            _ => false,
        }
    }

    fn host_connect(&mut self, id: &str, how: How) {
        let host = match self.host(id) {
            Some(host) => host,
            None => return,
        };
        self.file_sidebar.hosts.list.selected = Some(id.to_string());
        let argv = ssh_argv(&self.config, &host);
        let password = host.password.clone();
        let passphrase = host.key_passphrase.clone();
        let verb = match how {
            How::NewTab => t!("new tab", "新標籤", "新标签"),
            How::Split => t!("split", "分割窗格", "分屏"),
            How::Here => t!("this pane", "當前窗格", "当前窗格"),
        };
        self.file_sidebar.hosts.list.message =
            Some((tf!("Connecting to {} ({verb})", "正在連線 {}（{verb}）", "正在连接 {}（{verb}）", host.name), false));
        self.file_sidebar_blur();

        if how == How::Here {
            let pane = match self.get_active_pane_no_overlay() {
                Some(pane) => pane,
                None => return,
            };
            let pane_id = pane.pane_id();
            let env = self.file_sidebar.context.env;
            connect_pane(pane_id, &host, true);
            #[cfg(windows)]
            find_typed_ssh(
                pane_id,
                argv.last().cloned().unwrap_or_default(),
                self.window.clone(),
            );
            self.sidebar_fill(pane_id, shell_line(&argv, env), host.name.clone(), true);
            watch_login(pane_id, password, passphrase);
            return;
        }

        let spawn = SpawnCommand {
            label: Some(host.name.clone()),
            args: Some(argv),
            domain: SpawnTabDomain::DefaultDomain,
            ..SpawnCommand::default()
        };
        let spawn_where = match how {
            How::Split => SpawnWhere::SplitPane(SplitRequest {
                direction: SplitDirection::Horizontal,
                target_is_second: true,
                top_level: false,
                size: SplitSize::Percent(50),
            }),
            _ => SpawnWhere::NewTab,
        };
        let size = self.terminal_size;
        let term_config = Arc::new(TermConfig::with_config(self.config.clone()));
        let window_id = self.mux_window_id;
        let window = self.window.clone();
        promise::spawn::spawn(async move {
            match crate::spawn::spawn_command_pane(
                spawn,
                spawn_where,
                size,
                Some(window_id),
                term_config,
            )
            .await
            {
                Ok(pane) => {
                    let pane_id = pane.pane_id();
                    connect_pane(pane_id, &host, false);
                    if how == How::NewTab {
                        let mux = mux::Mux::get();
                        if let Some((_, _, tab_id)) = mux.resolve_pane_id(pane_id) {
                            if let Some(tab) = mux.get_tab(tab_id) {
                                tab.set_title(&host.name);
                            }
                        }
                    }
                    watch_login(pane_id, password, passphrase);
                }
                Err(err) => {
                    log::error!("connecting to {}: {err:#}", host.name);
                    let message = tf!("Cannot connect to {}: {err:#}", "連線 {} 失敗：{err:#}", "连接 {} 失败：{err:#}", host.name);
                    if let Some(window) = window {
                        window.notify(crate::termwindow::TermWindowNotif::Apply(Box::new(
                            move |term_window| {
                                term_window.file_sidebar.hosts.list.message =
                                    Some((message, true));
                                if let Some(window) = term_window.window.as_ref() {
                                    window.invalidate();
                                }
                            },
                        )));
                    }
                }
            }
        })
        .detach();
    }

    fn host_form(&mut self, id: Option<&str>) {
        let editing = id.and_then(|id| self.host(id));
        let title = if editing.is_some() {
            t!("Edit host", "編輯主機", "编辑主机")
        } else {
            t!("New host", "新增主機", "添加主机")
        };
        let h = editing.clone().unwrap_or_else(|| {
            // A new host goes into the group of the selected one
            let group = self
                .file_sidebar
                .hosts
                .list
                .selected
                .clone()
                .and_then(|id| self.host(&id))
                .map(|h| h.group)
                .unwrap_or_default();
            Host {
                group,
                port: 22,
                user: "root".to_string(),
                ..Host::default()
            }
        });
        let os = OSES.iter().position(|(o, _)| *o == h.os).unwrap_or(0);
        let labels: Vec<&str> = OSES.iter().map(|(_, l)| os_label(l)).collect();
        let form = Form::new(
            title,
            editing.map(|h| h.id),
            vec![
                FormField::text(t!("Name", "名稱", "名称"), &h.name, ""),
                FormField::text(t!("Group", "分組", "分组"), &h.group, t!("New or existing", "新名字就是新分組", "新名字就是新分组")),
                FormField::text(t!("Address", "地址", "地址"), &h.address, t!("IP or domain", "IP 或域名", "IP 或域名")),
                FormField::text(t!("Port", "連接埠", "端口"), &h.port.to_string(), ""),
                FormField::text(t!("User", "使用者", "用户"), &h.user, ""),
                FormField::secret(t!("Password", "密碼", "密码"), &h.password, t!("Filled in when connecting", "連線時自動填", "连接时自动填")),
                FormField::text(t!("Key file", "私鑰檔案", "私钥文件"), &h.key_file, t!("e.g. keys/web", "例如 keys/web", "例如 keys/web")),
                FormField::secret(t!("Passphrase", "私鑰口令", "私钥口令"), &h.key_passphrase, t!("Empty if it has none", "沒有就空著", "没有就留空")),
                FormField::choice(t!("System", "系統", "系统"), &labels, os, ""),
                FormField::text(t!("Forward", "本地轉發", "本地转发"), &h.forwards.join(" "), "8080:127.0.0.1:80"),
            ],
        );
        self.file_sidebar.hosts.form = Some(form);
        self.file_sidebar.hosts.list.message = None;
        self.file_sidebar.focus = Some(Focus::Form(0));
    }

    fn host_save(&mut self) {
        let form = match self.file_sidebar.hosts.form.clone() {
            Some(form) => form,
            None => return,
        };
        let name = form.text(0).trim().to_string();
        let group = match form.text(1).trim() {
            "" => t!("Ungrouped", "未分組", "未分组").to_string(),
            g => g.to_string(),
        };
        let address = form.text(2).trim().to_string();
        let port_text = form.text(3).trim().to_string();
        let port = if port_text.is_empty() {
            Some(22)
        } else {
            port_text.parse::<u16>().ok().filter(|p| *p > 0)
        };
        let error = if name.is_empty() {
            Some(t!("Enter a name", "名稱不能空", "名称不能为空").to_string())
        } else if address.is_empty() {
            Some(t!("Enter an address", "地址不能空", "地址不能为空").to_string())
        } else if port.is_none() {
            Some(tf!("Not a port: {port_text}", "埠不對：{port_text}", "端口不对：{port_text}"))
        } else {
            None
        };
        if let Some(error) = error {
            if let Some(f) = self.file_sidebar.hosts.form.as_mut() {
                f.error = Some(error);
            }
            return;
        }
        let id = form.editing.clone().unwrap_or_else(store::new_id);
        let saved_group = group.clone();
        let host = Host {
            id: id.clone(),
            name: name.clone(),
            group: group.clone(),
            address,
            port: port.unwrap_or(22),
            user: form.text(4).trim().to_string(),
            password: form.text(5),
            key_file: form.text(6).trim().to_string(),
            key_passphrase: form.text(7),
            os: OSES
                .get(form.choice(8))
                .map(|(o, _)| o.to_string())
                .unwrap_or_default(),
            forwards: form
                .text(9)
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .collect(),
        };
        let result = store::update_hosts(&self.config, |data| {
            match data.hosts.iter_mut().find(|h| h.id == host.id) {
                Some(h) => *h = host,
                None => data.hosts.push(host),
            }
            if !data.groups.contains(&group) {
                data.groups.push(group);
            }
        });
        match result {
            Ok(()) => {
                let view = &mut self.file_sidebar.hosts;
                view.form = None;
                view.list.reveal(&id, &saved_group);
                view.list.message = Some((tf!("Saved {name}", "已儲存：{name}", "已保存：{name}"), false));
                self.file_sidebar.focus = None;
            }
            Err(err) => {
                if let Some(f) = self.file_sidebar.hosts.form.as_mut() {
                    f.error = Some(format!("{err:#}"));
                }
            }
        }
    }

    fn host_delete(&mut self) {
        let form = match self.file_sidebar.hosts.form.as_mut() {
            Some(form) => form,
            None => return,
        };
        if !form.armed_delete {
            form.armed_delete = true;
            return;
        }
        let id = match form.editing.clone() {
            Some(id) => id,
            None => return,
        };
        let name = form.text(0);
        match store::update_hosts(&self.config, |data| data.hosts.retain(|h| h.id != id)) {
            Ok(()) => {
                let view = &mut self.file_sidebar.hosts;
                view.form = None;
                view.list.selected = None;
                view.list.message = Some((tf!("Deleted {name}", "已刪除：{name}", "已删除：{name}"), false));
                self.file_sidebar.focus = None;
            }
            Err(err) => {
                if let Some(f) = self.file_sidebar.hosts.form.as_mut() {
                    f.error = Some(format!("{err:#}"));
                }
            }
        }
    }

    /// Enter in the search box: connects the selected host, or the first
    pub(super) fn hosts_submit_search(&mut self) {
        let list = &self.file_sidebar.hosts.list;
        let id = list
            .selected
            .clone()
            .filter(|s| list.item_ids().contains(s))
            .or_else(|| list.item_ids().into_iter().next());
        if let Some(id) = id {
            if !self.host_jump(&id) {
                self.host_connect(&id, How::NewTab);
            }
        }
    }

    pub(super) fn hosts_submit_form(&mut self) {
        self.host_save();
    }

    pub(super) fn hosts_close_form(&mut self) -> bool {
        if self.file_sidebar.hosts.form.take().is_some() {
            self.file_sidebar.focus = None;
            true
        } else {
            false
        }
    }

    pub(super) fn mouse_event_hosts_view(
        &mut self,
        list_item: ListItem,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        match event.kind {
            WMEK::Move => {
                let hover = match list_item {
                    ListItem::Row(i) | ListItem::Action(i, _) => Some(i),
                    _ => None,
                };
                let view = &mut self.file_sidebar.hosts;
                if view.list.hover != hover {
                    view.list.hover = hover;
                    context.invalidate();
                }
                context.set_cursor(Some(match list_item {
                    ListItem::Search | ListItem::Form(FormItem::Field(_)) => CursorIcon::Text,
                    _ => CursorIcon::Default,
                }));
            }
            WMEK::VertScrollLines(amount) => {
                let view = &mut self.file_sidebar.hosts;
                match view.form.as_mut() {
                    Some(form) => {
                        let step = 40. * amount as f32;
                        form.scroll = (form.scroll - step).clamp(0., form.max_scroll);
                    }
                    None => {
                        let lines = 3 * amount.unsigned_abs() as usize;
                        let list = &mut view.list;
                        list.scroll = if amount > 0 {
                            list.scroll.saturating_sub(lines)
                        } else {
                            (list.scroll + lines).min(list.max_scroll)
                        };
                        list.hover = None;
                    }
                }
                context.invalidate();
            }
            WMEK::Press(MousePress::Left) => {
                self.hosts_click(list_item);
                context.invalidate();
            }
            _ => {}
        }
    }

    fn hosts_click(&mut self, list_item: ListItem) {
        match list_item {
            ListItem::Header(_) => self.host_form(None),
            ListItem::Search => self.file_sidebar.focus = Some(Focus::Search),
            ListItem::SearchClear => {
                let list = &mut self.file_sidebar.hosts.list;
                list.search.clear();
                list.scroll = 0;
                self.file_sidebar.focus = Some(Focus::Search);
            }
            ListItem::Context => self.file_sidebar_blur(),
            ListItem::Message => self.file_sidebar.hosts.list.message = None,
            ListItem::Background => {}
            ListItem::Row(idx) => {
                let now = Instant::now();
                let list = &mut self.file_sidebar.hosts.list;
                let double = matches!(list.last_click, Some((i, at)) if i == idx && now - at < DOUBLE_CLICK);
                // A third click is the first of the next double click
                list.last_click = if double { None } else { Some((idx, now)) };
                match list.rows.get(idx).cloned() {
                    Some(Row::Section { key, open, .. }) => {
                        list.collapsed.insert(key, open);
                    }
                    Some(Row::Item { id, .. }) => {
                        list.selected = Some(id.clone());
                        if double && !self.host_jump(&id) {
                            self.host_connect(&id, How::NewTab);
                        }
                    }
                    None => {}
                }
            }
            ListItem::Action(idx, action) => {
                let id = match self.host_row_id(idx) {
                    Some(id) => id,
                    None => return,
                };
                match action {
                    1 => self.host_connect(&id, How::NewTab),
                    2 => self.host_connect(&id, How::Split),
                    3 => self.host_connect(&id, How::Here),
                    _ => self.host_form(Some(&id)),
                }
            }
            ListItem::Form(form_item) => match form_item {
                FormItem::Field(i) => self.file_sidebar.focus = Some(Focus::Form(i)),
                FormItem::Choice(i, o) => {
                    if let Some(form) = self.file_sidebar.hosts.form.as_mut() {
                        if let Some(FieldKind::Choice { value, .. }) =
                            form.fields.get_mut(i).map(|f| &mut f.kind)
                        {
                            *value = o;
                        }
                        form.armed_delete = false;
                    }
                }
                FormItem::Save => self.host_save(),
                FormItem::Cancel => {
                    self.hosts_close_form();
                }
                FormItem::Delete => self.host_delete(),
                FormItem::Background => {}
            },
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn prompts() {
        assert!(is_password_prompt("root@1.2.3.4's password:"));
        assert!(is_password_prompt("password:"));
        assert!(is_password_prompt("(root@host) password:"));
        assert!(!is_password_prompt("[sudo] password for root:"));
        assert!(!is_password_prompt("echo password:x"));
    }

    #[test]
    fn quoting() {
        let argv: Vec<String> = ["C:/Program Files/Git/usr/bin/ssh.exe", "-p", "22000", "root@1.2.3.4"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            shell_line(&argv, "pwsh"),
            "& 'C:/Program Files/Git/usr/bin/ssh.exe' -p 22000 root@1.2.3.4"
        );
        assert_eq!(
            shell_line(&argv, "gitbash"),
            "'C:/Program Files/Git/usr/bin/ssh.exe' -p 22000 root@1.2.3.4"
        );
    }
}
