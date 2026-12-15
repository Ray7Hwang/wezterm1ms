//! The commands view: the commands kept in `snippets.json`, in groups.
//! The groups for the environment of the pane the sidebar works on come
//! first and open, those for any after them, and the rest is behind one
//! line at the end, which shows them when clicked. A click on a
//! command puts it on the pane's command line; its buttons run it, fill it
//! in, copy it or edit it. A command for another environment wants a
//! second click. The form adds, edits and deletes commands; the Lua
//! config's command palette (Alt+S) reads the same file.

use super::form::{FieldKind, Form, FormField};
use super::icons::*;
use super::list::{first_line, matches, FormItem, ListItem, ListSpec, ListState, Row};
use super::store::{self, Snippet, SnippetGroup};
use super::{Focus, Kit, SidebarItem};
use crate::termwindow::box_model::ComputedElement;
use config::keyassignment::ClipboardCopyDestination;
use config::{t, tf};
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};
use window::{CursorIcon, MouseEvent, MouseEventKind as WMEK, MousePress, RectF, WindowOps};

/// What commands can be for, named by env_label; the first is for any
const ENVS: &[&str] = &["", "linux", "gitbash", "pwsh", "macos"];
/// The key of the line the groups for other environments are behind: no
/// group has such a name
const OTHERS: &str = "\0others";
const DOUBLE_CLICK: Duration = Duration::from_millis(450);

#[derive(Default)]
pub(super) struct SnippetsView {
    pub list: ListState,
    pub form: Option<Form>,
    /// A command for another environment was clicked once
    warned: Option<String>,
}

impl SnippetsView {
    pub fn hash_state<H: Hasher>(&self, h: &mut H) {
        self.list.hash_state(h);
        self.form.hash(h);
    }
}

/// 2: for the environment, 1: for all, 0: for others
fn fit(group: &SnippetGroup, env: &str) -> u8 {
    if group.env.is_empty() {
        1
    } else if group.env.iter().any(|e| e == env) {
        2
    } else {
        0
    }
}

fn item(list_item: ListItem) -> SidebarItem {
    SidebarItem::Snippets(list_item)
}

impl crate::TermWindow {
    /// Makes the rows again, from the file, the pane and the search
    pub(super) fn snippets_view_refresh(&mut self) {
        let (data, error) = store::snippets(&self.config);
        let colors = self.file_sidebar_colors();
        let env = self.file_sidebar.context.env;
        let view = &mut self.file_sidebar.snippets;
        let terms = view.list.terms();
        let mut groups = data.group_order();
        // Stable: the order of the file within each kind
        groups.sort_by_key(|g| std::cmp::Reverse(fit(g, env)));
        let mut rows = vec![];
        let mut others_open = None;
        for group in &groups {
            let fit = fit(group, env);
            let items: Vec<&Snippet> = data
                .snippets
                .iter()
                .filter(|s| {
                    s.group == group.name && matches(&terms, &[&s.name, &s.cmd, &group.name])
                })
                .collect();
            if items.is_empty() {
                continue;
            }
            if fit == 0 {
                // The first of the rest, which come last
                let open = match others_open {
                    Some(open) => open,
                    None => {
                        let open = view.list.is_open(OTHERS, false);
                        others_open = Some(open);
                        let count = data
                            .snippets
                            .iter()
                            .filter(|s| {
                                matches(&terms, &[&s.name, &s.cmd, &s.group])
                                    && groups
                                        .iter()
                                        .any(|g| g.name == s.group && self::fit(g, env) == 0)
                            })
                            .count();
                        rows.push(Row::Section {
                            key: OTHERS.to_string(),
                            title: tf!("For other systems (this is {})", "給其他環境用的（現在是 {}）", "给其他环境用的（现在是 {}）", super::context::env_label(env)),
                            count,
                            open,
                            note: String::new(),
                        });
                        open
                    }
                };
                if !open {
                    break;
                }
            }
            let open = view.list.is_open(&group.name, true);
            let note = if fit == 0 {
                group
                    .env
                    .iter()
                    .map(|e| super::context::env_label(e))
                    .collect::<Vec<_>>()
                    .join(" / ")
            } else {
                String::new()
            };
            rows.push(Row::Section {
                key: group.name.clone(),
                title: group.name.clone(),
                count: items.len(),
                open,
                // Said once is enough: Linux, for the group "Linux"
                note: if group.name.contains(&note) { String::new() } else { note },
            });
            if !open {
                continue;
            }
            for s in items {
                let multiline = s.cmd.trim_end().contains('\n');
                rows.push(Row::Item {
                    id: s.id.clone(),
                    title: s.name.clone(),
                    sub: first_line(&s.cmd),
                    tag: multiline.then(|| (t!("Multi-line", "多行", "多行").to_string(), colors.dim)),
                    actions: vec![(RUN, 1), (COPY, 3), (EDIT, 4)],
                    selected: view.list.selected.as_deref() == Some(s.id.as_str()),
                });
            }
        }
        if let Some(error) = error {
            view.list.message = Some((error, true));
        }
        view.list.set_rows(rows);
    }

    pub(super) fn build_snippets_view(
        &mut self,
        kit: &Kit,
        area: RectF,
    ) -> anyhow::Result<Vec<ComputedElement>> {
        let focus = self.file_sidebar.focus;
        let list = std::mem::take(&mut self.file_sidebar.snippets.list);
        let form = self.file_sidebar.snippets.form.clone();
        let spec = ListSpec {
            header_buttons: vec![(ADD, 1, form.as_ref().map_or(false, |f| f.editing.is_none()))],
            hint: tf!("Click to insert into {}", "點一下填到 {} 的命令列", "点一下填到 {} 的命令行", self.file_sidebar.context.place()),
            search_placeholder: t!("Search commands", "搜尋命令", "搜索命令"),
            search_focused: focus == Some(Focus::Search),
            empty: if list.search.text.trim().is_empty() {
                t!("No commands yet. Add one with + above", "還沒有命令，點右上角的 + 新增", "还没有命令，点右上角的 + 添加")
            } else {
                t!("Nothing found", "沒有找到", "没有找到")
            },
            item,
        };
        let built = self.build_list(kit, area, &spec, &list, form.is_some());
        self.file_sidebar.snippets.list = list;
        let built = built?;
        self.file_sidebar.snippets.list.max_scroll = built.max_scroll;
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
            if let Some(f) = self.file_sidebar.snippets.form.as_mut() {
                f.max_scroll = drawn.max_scroll;
            }
        }
        self.file_sidebar.caret = caret;
        Ok(out)
    }

    fn snippet(&self, id: &str) -> Option<(Snippet, SnippetGroup)> {
        let (data, _) = store::snippets(&self.config);
        let s = data.snippets.iter().find(|s| s.id == id)?.clone();
        let group = data
            .groups
            .iter()
            .find(|g| g.name == s.group)
            .cloned()
            .unwrap_or_else(|| SnippetGroup {
                name: s.group.clone(),
                env: vec![],
            });
        Some((s, group))
    }

    fn row_id(&self, idx: usize) -> Option<String> {
        match self.file_sidebar.snippets.list.rows.get(idx) {
            Some(Row::Item { id, .. }) => Some(id.clone()),
            _ => None,
        }
    }

    /// Puts a command on the command line of the pane, or runs it; a
    /// command for another environment the second time only
    fn snippet_fill(&mut self, id: &str, run: bool) {
        let (s, group) = match self.snippet(id) {
            Some(found) => found,
            None => return,
        };
        let env = self.file_sidebar.context.env;
        let view = &mut self.file_sidebar.snippets;
        view.list.selected = Some(id.to_string());
        if fit(&group, env) == 0 && view.warned.as_deref() != Some(id) {
            view.warned = Some(id.to_string());
            let envs: Vec<&str> = group
                .env
                .iter()
                .map(|e| super::context::env_label(e))
                .collect();
            view.list.message = Some((
                tf!(
                    "Made for {}, but this is {}. Click again to {} it anyway",
                    "這條是給 {} 用的，當前是 {}；再點一次照樣{}",
                    "这条是给 {} 用的，当前是 {}；再点一次照样{}",
                    envs.join(" / "),
                    super::context::env_label(env),
                    if run {
                        t!("run", "執行", "执行")
                    } else {
                        t!("insert", "填入", "填入")
                    }
                ),
                true,
            ));
            return;
        }
        view.warned = None;
        let pane_id = match self.get_active_pane_no_overlay() {
            Some(pane) => pane.pane_id(),
            None => return,
        };
        let ctx = &self.file_sidebar.context;
        let place = tf!("tab {}", "標籤 {}", "标签 {}", ctx.tab);
        self.file_sidebar.snippets.list.message = Some((
            if run {
                tf!("Ran in {place}: {}", "已在{place} 執行：{}", "已在{place} 执行：{}", s.name)
            } else {
                tf!("Inserted into {place}: {}", "已填入{place}：{}", "已填入{place}：{}", s.name)
            },
            false,
        ));
        self.file_sidebar_blur();
        let cmd = s.cmd.trim_end_matches(['\n', '\r']).to_string();
        self.sidebar_fill(pane_id, cmd, s.name.clone(), run);
    }

    fn snippet_form(&mut self, id: Option<&str>) {
        let (title, editing, name, group, env, cmd, run) = match id.and_then(|id| self.snippet(id)) {
            Some((s, g)) => (
                t!("Edit command", "編輯命令", "编辑命令"),
                Some(s.id.clone()),
                s.name,
                s.group,
                g.env.first().cloned().unwrap_or_default(),
                s.cmd,
                s.run,
            ),
            None => {
                // A new command goes into the group of the selected one
                let group = self
                    .file_sidebar
                    .snippets
                    .list
                    .selected
                    .clone()
                    .and_then(|id| self.snippet(&id))
                    .map(|(s, g)| (s.group, g.env.first().cloned().unwrap_or_default()))
                    .unwrap_or_default();
                (t!("New command", "新增命令", "添加命令"), None, String::new(), group.0, group.1, String::new(), false)
            }
        };
        let env_index = ENVS.iter().position(|e| *e == env).unwrap_or(0);
        let labels: Vec<&str> = ENVS.iter().map(|e| super::context::env_label(e)).collect();
        let form = Form::new(
            title,
            editing,
            vec![
                FormField::text(t!("Name", "名稱", "名称"), &name, ""),
                FormField::text(t!("Group", "分組", "分组"), &group, t!("New or existing", "新名字就是新分組", "新名字就是新分组")),
                FormField::choice(t!("For", "環境", "环境"), &labels, env_index, t!("Shared by the group", "整組共用", "整组共用")),
                FormField::multiline(t!("Command", "命令", "命令"), &cmd, t!("One or more lines, Ctrl+Enter to save", "可以多行，Ctrl+Enter 儲存", "可以多行，Ctrl+Enter 保存")),
                FormField::choice(
                    t!("On click", "選中後", "选中后"),
                    &[t!("Insert", "只填入", "只填入"), t!("Run", "直接執行", "直接执行")],
                    run as usize,
                    "",
                ),
            ],
        );
        let view = &mut self.file_sidebar.snippets;
        view.form = Some(form);
        view.list.message = None;
        self.file_sidebar.focus = Some(Focus::Form(0));
    }

    fn snippet_save(&mut self) {
        let form = match self.file_sidebar.snippets.form.clone() {
            Some(form) => form,
            None => return,
        };
        let name = form.text(0).trim().to_string();
        let group = match form.text(1).trim() {
            "" => t!("Ungrouped", "未分組", "未分组").to_string(),
            g => g.to_string(),
        };
        let env: Vec<String> = match ENVS.get(form.choice(2)) {
            Some(e) if !e.is_empty() => vec![e.to_string()],
            _ => vec![],
        };
        let cmd = form.text(3).trim_end().to_string();
        let run = form.choice(4) == 1;
        let error = if name.is_empty() {
            Some(t!("Enter a name", "名稱不能空", "名称不能为空"))
        } else if cmd.trim().is_empty() {
            Some(t!("Enter a command", "命令不能空", "命令不能为空"))
        } else {
            None
        };
        if let Some(error) = error {
            if let Some(f) = self.file_sidebar.snippets.form.as_mut() {
                f.error = Some(error.to_string());
            }
            return;
        }
        let id = form.editing.clone().unwrap_or_else(store::new_id);
        let saved_group = group.clone();
        let snippet = Snippet {
            id: id.clone(),
            name: name.clone(),
            group: group.clone(),
            cmd,
            run,
        };
        let result = store::update_snippets(&self.config, |data| {
            match data.snippets.iter_mut().find(|s| s.id == snippet.id) {
                Some(s) => *s = snippet,
                None => data.snippets.push(snippet),
            }
            match data.groups.iter_mut().find(|g| g.name == group) {
                Some(g) => g.env = env,
                None => data.groups.push(SnippetGroup { name: group, env }),
            }
        });
        match result {
            Ok(()) => {
                let view = &mut self.file_sidebar.snippets;
                view.form = None;
                view.list.reveal(&id, &saved_group);
                view.list.message = Some((tf!("Saved {name}", "已儲存：{name}", "已保存：{name}"), false));
                self.file_sidebar.focus = None;
            }
            Err(err) => {
                if let Some(f) = self.file_sidebar.snippets.form.as_mut() {
                    f.error = Some(format!("{err:#}"));
                }
            }
        }
    }

    fn snippet_delete(&mut self) {
        let form = match self.file_sidebar.snippets.form.as_mut() {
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
        match store::update_snippets(&self.config, |data| data.snippets.retain(|s| s.id != id)) {
            Ok(()) => {
                let view = &mut self.file_sidebar.snippets;
                view.form = None;
                view.list.selected = None;
                view.list.message = Some((tf!("Deleted {name}", "已刪除：{name}", "已删除：{name}"), false));
                self.file_sidebar.focus = None;
            }
            Err(err) => {
                if let Some(f) = self.file_sidebar.snippets.form.as_mut() {
                    f.error = Some(format!("{err:#}"));
                }
            }
        }
    }

    /// Enter in the search box: the selected command, or the first
    pub(super) fn snippets_submit_search(&mut self) {
        let list = &self.file_sidebar.snippets.list;
        let id = list
            .selected
            .clone()
            .filter(|s| list.item_ids().contains(s))
            .or_else(|| list.item_ids().into_iter().next());
        if let Some(id) = id {
            self.snippet_fill(&id, false);
        }
    }

    /// Enter in a field of the form, or Ctrl+Enter
    pub(super) fn snippets_submit_form(&mut self) {
        self.snippet_save();
    }

    pub(super) fn snippets_close_form(&mut self) -> bool {
        if self.file_sidebar.snippets.form.take().is_some() {
            self.file_sidebar.focus = None;
            true
        } else {
            false
        }
    }

    pub(super) fn mouse_event_snippets_view(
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
                let view = &mut self.file_sidebar.snippets;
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
                let view = &mut self.file_sidebar.snippets;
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
                self.snippets_click(list_item);
                context.invalidate();
            }
            _ => {}
        }
    }

    fn snippets_click(&mut self, list_item: ListItem) {
        match list_item {
            ListItem::Header(_) => self.snippet_form(None),
            ListItem::Search => {
                self.file_sidebar.focus = Some(Focus::Search);
            }
            ListItem::SearchClear => {
                let list = &mut self.file_sidebar.snippets.list;
                list.search.clear();
                list.scroll = 0;
                self.file_sidebar.focus = Some(Focus::Search);
            }
            ListItem::Context => self.file_sidebar_blur(),
            ListItem::Message => self.file_sidebar.snippets.list.message = None,
            ListItem::Background => {}
            ListItem::Row(idx) => {
                let now = Instant::now();
                let list = &mut self.file_sidebar.snippets.list;
                let double = matches!(list.last_click, Some((i, at)) if i == idx && now - at < DOUBLE_CLICK);
                list.last_click = Some((idx, now));
                match list.rows.get(idx).cloned() {
                    Some(Row::Section { key, open, .. }) => {
                        list.collapsed.insert(key, open);
                    }
                    // The second click of a double click doesn't fill it
                    // in twice
                    Some(Row::Item { id, .. }) if !double => self.snippet_fill(&id, false),
                    _ => {}
                }
            }
            ListItem::Action(idx, action) => {
                let id = match self.row_id(idx) {
                    Some(id) => id,
                    None => return,
                };
                match action {
                    1 => self.snippet_fill(&id, true),
                    2 => self.snippet_fill(&id, false),
                    3 => {
                        if let Some((s, _)) = self.snippet(&id) {
                            self.copy_to_clipboard(
                                ClipboardCopyDestination::Clipboard,
                                s.cmd.trim_end().to_string(),
                            );
                            let list = &mut self.file_sidebar.snippets.list;
                            list.selected = Some(id);
                            list.message = Some((tf!("Copied {}", "已複製：{}", "已复制：{}", s.name), false));
                        }
                    }
                    _ => self.snippet_form(Some(&id)),
                }
            }
            ListItem::Form(form_item) => match form_item {
                FormItem::Field(i) => self.file_sidebar.focus = Some(Focus::Form(i)),
                FormItem::Choice(i, o) => {
                    if let Some(form) = self.file_sidebar.snippets.form.as_mut() {
                        if let Some(FieldKind::Choice { value, .. }) =
                            form.fields.get_mut(i).map(|f| &mut f.kind)
                        {
                            *value = o;
                        }
                        form.armed_delete = false;
                    }
                }
                FormItem::Save => self.snippet_save(),
                FormItem::Cancel => {
                    self.snippets_close_form();
                }
                FormItem::Delete => self.snippet_delete(),
                FormItem::Background => {}
            },
        }
    }
}
