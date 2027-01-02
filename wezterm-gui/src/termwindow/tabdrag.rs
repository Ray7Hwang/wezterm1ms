//! Chrome style dragging of tabs:
//!
//! * along the tab bar: reorders the tabs
//! * onto the tab bar of another window: moves the tab there, closing the
//!   source window if that was its last tab
//! * anywhere else: tears the tab off into a new window
//! * the only tab of a window: the window follows the mouse, and can be dropped
//!   onto the tab bar of another window to merge the two
//! * Esc while dragging: puts everything back
//! * no drag at all, but a double click: opens the directory of the tab in
//!   the file manager
//!
//! Finding the window under the cursor is only implemented for Windows and
//! macOS; elsewhere reordering and tearing off still work, but merging doesn't.
//!
//! Mouse positions on the screen and window positions are ScreenPoints; the
//! mouse position within the window, and the size of the window, are pixels
//! of the window. On macOS the two differ in scale when the window is on a
//! screen with a scale other than that of the primary screen: see
//! TabDrag::scale.
//!
//! Tabs of mux client domains (`multiplexing = "WezTerm"`) can only be reordered:
//! their placement is owned by the mux server, and would be undone on resync.

use super::{TermWindow, TermWindowNotif, UIItem, UIItemType};
use crate::frontend::front_end;
use crate::tabbar::TabBarItem;
use ::window::{
    Connection, ConnectionOps, CursorIcon, MouseButtons, MouseEvent, PhysKeyCode, Point,
    RawKeyEvent, ScreenPoint, Window, WindowOps, WindowState,
};
use config::{Dimension, GeometryOrigin, GuiPosition};
use mux::tab::{Tab, TabId};
use mux::window::WindowId as MuxWindowId;
use mux::Mux;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;
use wezterm_client::domain::ClientDomain;
use wezterm_term::TerminalSize;

/// Mouse travel, in pixels at 96 dpi, that turns a click into a drag
const DRAG_THRESHOLD: isize = 6;
/// Width of the insertion marker, in pixels at 96 dpi
const MARKER_WIDTH: f32 = 3.;
/// Width of the label following the cursor, in cells
#[cfg(windows)]
const GHOST_WIDTH_CELLS: usize = 28;

thread_local! {
    /// The windows of torn off tabs that have yet to show up, see
    /// is_torn_off_window
    static TORN_OFF_WINDOWS: RefCell<HashSet<MuxWindowId>> = RefCell::new(HashSet::new());
}

/// Whether the new gui window for this mux window is for a tab that was
/// torn off. Its place was worked out from an estimate of its size, so
/// once its real size is known it is moved, if need be, to be all on the
/// monitor that it was dropped on. Answers true once.
pub(super) fn is_torn_off_window(mux_window_id: MuxWindowId) -> bool {
    TORN_OFF_WINDOWS.with(|ids| ids.borrow_mut().remove(&mux_window_id))
}

pub struct TabDrag {
    tab_id: TabId,
    /// Where the tab was when the drag began; Esc puts it back there
    origin_idx: usize,
    start_event: MouseEvent,
    pressed_at: Instant,
    /// Mouse position relative to the left edge of the tab
    grab_x: isize,
    /// ScreenPoint pixels per pixel of the window, as of the start of the drag
    scale: f64,
    can_leave_window: bool,
    /// Set once the mouse has moved far enough to not be a click
    active: bool,
    /// The only tab of a window that isn't maximized:
    /// the window follows the mouse, rather than tearing the tab off
    moves_window: bool,
    in_own_tab_bar: bool,
    cursor_x: isize,
    /// The window that is currently showing our insertion marker
    hover_window: Option<Window>,
    #[cfg(windows)]
    ghost: Option<::window::DragGhost>,
}

impl TabDrag {
    /// Where to draw the dragged tab, if it is floating over our own tab bar
    pub fn floating_tab_x(&self) -> Option<f32> {
        if self.active && self.in_own_tab_bar {
            Some((self.cursor_x - self.grab_x).max(0) as f32)
        } else {
            None
        }
    }
}

/// Where to put the window when a tab is torn off
#[derive(Clone, Copy)]
struct TearOff {
    top_left: ScreenPoint,
    /// When tearing off of a maximized window: a size suitable for a new window
    size: Option<TerminalSize>,
}

fn tab_can_leave_window(tab: &Arc<Tab>) -> bool {
    let mux = Mux::get();
    tab.iter_panes_ignoring_zoom().iter().all(|pos| {
        mux.get_domain(pos.pane.domain_id()).map_or(true, |domain| {
            domain.downcast_ref::<ClientDomain>().is_none()
        })
    })
}

#[cfg(any(windows, target_os = "macos"))]
fn topmost_window_at(point: ScreenPoint, skip: Option<&Window>) -> Option<(Window, Point)> {
    Window::topmost_at_screen_point(point, skip)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn topmost_window_at(_point: ScreenPoint, _skip: Option<&Window>) -> Option<(Window, Point)> {
    None
}

/// Pixels of the window, in ScreenPoint pixels
pub(super) fn to_screen(pixels: isize, scale: f64) -> isize {
    (pixels as f64 * scale).round() as isize
}

/// Moves the tab into a new window of its own, unless it already has a window
/// to itself. In that case dropping it where it is was all there was to do.
fn tear_off_tab(tab_id: TabId, src_mux_window_id: MuxWindowId, tear_off: TearOff) {
    let mux = Mux::get();
    if mux
        .get_window(src_mux_window_id)
        .map_or(true, |window| window.count_tabs() < 2)
    {
        return;
    }

    // This origin is the top left of the virtual screen, rather than 0,0: they
    // differ if there is a monitor to the left of, or above, the primary one.
    let origin = Connection::get()
        .and_then(|conn| conn.screens().ok())
        .map_or_else(ScreenPoint::zero, |screens| screens.virtual_rect.origin);
    let position = GuiPosition {
        x: Dimension::Pixels((tear_off.top_left.x - origin.x) as f32),
        y: Dimension::Pixels((tear_off.top_left.y - origin.y) as f32),
        origin: GeometryOrigin::ScreenCoordinateSystem,
    };
    let builder = mux.new_empty_window(Some(mux.active_workspace()), Some(position));
    if let Err(err) = mux.move_tab_to_window(tab_id, *builder, None, tear_off.size) {
        log::error!("tearing off tab {tab_id}: {err:#}");
        mux.kill_window(*builder);
    } else {
        TORN_OFF_WINDOWS.with(|ids| ids.borrow_mut().insert(*builder));
    }
    // Dropping the builder is what brings up the gui window for it
    drop(builder);
}

impl TermWindow {
    pub(super) fn tab_drag_begin(&mut self, tab_idx: usize, event: &MouseEvent) {
        let mux = Mux::get();
        let (tab, tab_count) = match mux.get_window(self.mux_window_id) {
            Some(window) => match window.get_tab_at_idx(tab_idx) {
                Some(tab) => (Arc::clone(tab), window.count_tabs()),
                None => return,
            },
            None => return,
        };
        let tab_left = self
            .last_ui_item
            .as_ref()
            .map_or(event.coords.x, |item| item.x as isize);

        self.tab_drag = Some(TabDrag {
            tab_id: tab.tab_id(),
            origin_idx: tab_idx,
            start_event: event.clone(),
            pressed_at: Instant::now(),
            grab_x: event.coords.x - tab_left,
            scale: self.screen_pixels_per_pixel(),
            can_leave_window: tab_can_leave_window(&tab),
            active: false,
            moves_window: tab_count == 1 && !self.is_maximized(),
            in_own_tab_bar: true,
            cursor_x: event.coords.x,
            hover_window: None,
            #[cfg(windows)]
            ghost: None,
        });
    }

    pub(super) fn tab_drag_move(&mut self, event: &MouseEvent, context: &dyn WindowOps) {
        // The button came up without us hearing of it, eg: focus was
        // taken away mid-drag and with it the mouse capture
        if !event.mouse_buttons.contains(MouseButtons::LEFT) {
            self.tab_drag_cancel(context);
            return;
        }

        let threshold = DRAG_THRESHOLD * self.dimensions.dpi as isize / 96;
        let in_own_tab_bar = self.tab_bar_slot_at(event.coords).is_some();

        let (moves_window, can_leave_window, grab, scale, began) = {
            let drag = match self.tab_drag.as_mut() {
                Some(drag) => drag,
                None => return,
            };
            let start = &drag.start_event;
            let began = !drag.active;
            if began {
                let dx = (event.screen_coords.x - start.screen_coords.x).abs();
                let dy = (event.screen_coords.y - start.screen_coords.y).abs();
                if dx.max(dy) < to_screen(threshold, drag.scale) {
                    return;
                }
                drag.active = true;
            }
            (
                drag.moves_window,
                drag.can_leave_window,
                start.coords,
                drag.scale,
                began,
            )
        };
        // Every time, as a mouse leave event resets it
        context.set_cursor(Some(CursorIcon::Grabbing));

        // The window that follows the mouse goes in front of the others, so
        // as not to disappear behind the window that it is dropped onto.
        // The click on its tab normally did that already, but not always:
        // not for clicks made up by a program, as in testing (seen on macOS).
        #[cfg(target_os = "macos")]
        if began && moves_window {
            context.focus();
        }
        #[cfg(not(target_os = "macos"))]
        let _ = began;

        if moves_window {
            // The grab is converted with the scale from the start of the
            // drag: the window keeps its size in points as it goes onto a
            // screen of another scale, and the mouse stays on the same spot
            context.set_window_position(ScreenPoint::new(
                event.screen_coords.x - to_screen(grab.x, scale),
                event.screen_coords.y - to_screen(grab.y, scale),
            ));
            if can_leave_window {
                self.tab_drag_update_hover(event);
            }
            return;
        }

        if in_own_tab_bar {
            self.tab_drag_set_hover(None);
            if let Some(drag) = self.tab_drag.as_mut() {
                drag.in_own_tab_bar = true;
                #[cfg(windows)]
                {
                    drag.ghost = None;
                }
            }
            self.tab_drag_reorder(event.coords.x);
            context.invalidate();
            return;
        }

        let left_tab_bar = self.tab_drag.as_mut().map_or(false, |drag| {
            std::mem::replace(&mut drag.in_own_tab_bar, false)
        });
        if left_tab_bar {
            context.invalidate();
        }
        if can_leave_window {
            self.tab_drag_update_hover(event);
            self.tab_drag_update_ghost(event);
        }
    }

    pub(super) fn tab_drag_finish(&mut self, event: &MouseEvent, context: &dyn WindowOps) {
        let drag = match self.tab_drag.as_ref() {
            Some(drag) => drag,
            None => return,
        };
        let (active, moves_window, can_leave_window, tab_id, pressed_at) = (
            drag.active,
            drag.moves_window,
            drag.can_leave_window,
            drag.tab_id,
            drag.pressed_at,
        );
        let in_own_tab_bar = !moves_window && self.tab_bar_slot_at(event.coords).is_some();
        let target = if active && !in_own_tab_bar && can_leave_window {
            self.tab_drag_target_window(event.screen_coords)
        } else {
            None
        };
        let tear_off = self.tab_drag_tear_off_placement(event);

        self.tab_drag_set_hover(None);
        self.tab_drag = None;
        context.set_cursor(Some(CursorIcon::Default));
        context.invalidate();

        if !active {
            self.tab_clicked(tab_id, pressed_at);
            return;
        }
        self.tab_click = None;
        if in_own_tab_bar {
            self.tab_drag_settle(event.coords.x);
            return;
        }
        if !can_leave_window {
            if !moves_window {
                wezterm_toast_notification::persistent_toast_notification(
                    "WezTerm",
                    "This tab belongs to a multiplexer domain, and can only be reordered",
                );
            }
            return;
        }

        self.tab_drag_cancel_overlays(tab_id);
        let src_mux_window_id = self.mux_window_id;
        match target {
            Some((window, client)) => {
                window.notify(TermWindowNotif::Apply(Box::new(move |tw| {
                    tw.tab_drop_accept(tab_id, src_mux_window_id, client, tear_off);
                })));
            }
            None => tear_off_tab(tab_id, src_mux_window_id, tear_off),
        }
    }

    /// The tab was clicked, not dragged. The second click of a double click
    /// opens the directory of the tab in the file manager; the first one
    /// has already switched to the tab.
    fn tab_clicked(&mut self, tab_id: TabId, pressed_at: Instant) {
        let double_click = self.tab_click.take().map_or(false, |(last, at)| {
            last == tab_id && pressed_at.duration_since(at) <= super::double_click_time()
        });
        if !double_click {
            self.tab_click = Some((tab_id, pressed_at));
            return;
        }
        let tab_idx = Mux::get()
            .get_window(self.mux_window_id)
            .and_then(|window| window.get_tab_idx_for_id(tab_id));
        if let Some(tab_idx) = tab_idx {
            self.open_tab_dir(tab_idx);
        }
    }

    /// Esc puts the tab, or the window, back to where it was before the drag.
    /// Returns true if the key was consumed.
    pub(super) fn tab_drag_key_event(
        &mut self,
        key: &RawKeyEvent,
        context: &dyn WindowOps,
    ) -> bool {
        let active = self.tab_drag.as_ref().map_or(false, |drag| drag.active);
        if !active || !key.key_is_down || key.phys_code != Some(PhysKeyCode::Escape) {
            return false;
        }

        if let Some(drag) = self.tab_drag.as_ref() {
            let (origin_idx, tab_id) = (drag.origin_idx, drag.tab_id);
            if drag.moves_window {
                let start = &drag.start_event;
                context.set_window_position(ScreenPoint::new(
                    start.screen_coords.x - to_screen(start.coords.x, drag.scale),
                    start.screen_coords.y - to_screen(start.coords.y, drag.scale),
                ));
            } else if self.tab_drag_active_tab_idx(tab_id).is_some() {
                self.move_tab(origin_idx).ok();
            }
        }
        self.tab_drag_cancel(context);
        true
    }

    fn tab_drag_cancel(&mut self, context: &dyn WindowOps) {
        self.tab_drag_set_hover(None);
        self.tab_drag = None;
        context.set_cursor(Some(CursorIcon::Default));
        context.invalidate();
    }

    /// See TabDrag::scale
    pub(super) fn screen_pixels_per_pixel(&self) -> f64 {
        #[cfg(target_os = "macos")]
        if let Some(window) = self.window.as_ref() {
            return window.screen_pixels_per_pixel();
        }
        1.
    }

    fn is_maximized(&self) -> bool {
        self.window_state
            .intersects(WindowState::MAXIMIZED | WindowState::FULL_SCREEN)
    }

    /// The index of the dragged tab, as long as it is the active tab
    /// of this window. It normally is, as pressing the mouse activated it.
    fn tab_drag_active_tab_idx(&self, tab_id: TabId) -> Option<usize> {
        let mux = Mux::get();
        let window = mux.get_window(self.mux_window_id)?;
        let active_idx = window.get_active_tab_idx();
        (window.get_tab_at_idx(active_idx)?.tab_id() == tab_id).then_some(active_idx)
    }

    fn tab_items(&self) -> Vec<(usize, bool, &UIItem)> {
        let mut items: Vec<_> = self
            .ui_items
            .iter()
            .filter_map(|item| match item.item_type {
                UIItemType::TabBar(TabBarItem::Tab { tab_idx, active }) => {
                    Some((tab_idx, active, item))
                }
                _ => None,
            })
            .collect();
        items.sort_by_key(|(tab_idx, _, _)| *tab_idx);
        items
    }

    /// The vertical extent of the tab bar, as of the last paint
    fn tab_bar_band(&self) -> Option<(isize, isize)> {
        self.ui_items
            .iter()
            .filter(|item| matches!(item.item_type, UIItemType::TabBar(_)))
            .map(|item| (item.y as isize, (item.y + item.height) as isize))
            .reduce(|(top, bottom), (t, b)| (top.min(t), bottom.max(b)))
    }

    /// If `point` is over the tab bar, or close enough to it, returns the
    /// index that a tab dropped there would get, along with the x position
    /// of the boundary between tabs at which it would appear.
    fn tab_bar_slot_at(&self, point: Point) -> Option<(usize, f32)> {
        let (top, bottom) = self.tab_bar_band()?;
        let slack = self.render_metrics.cell_size.height;
        if point.y < top - slack
            || point.y >= bottom + slack
            || point.x < 0
            || point.x >= self.dimensions.pixel_width as isize
        {
            return None;
        }

        let tabs = self.tab_items();
        for (tab_idx, _, item) in &tabs {
            if point.x < (item.x + item.width / 2) as isize {
                return Some((*tab_idx, item.x as f32));
            }
        }
        match tabs.last() {
            Some((tab_idx, _, item)) => Some((*tab_idx + 1, (item.x + item.width) as f32)),
            None => Some((0, 0.)),
        }
    }

    /// While dragging along our own tab bar: swaps the dragged tab with its
    /// neighbor once the mouse is past the middle of that neighbor.
    fn tab_drag_reorder(&mut self, x: isize) {
        let (tab_id, prior_x) = match self.tab_drag.as_mut() {
            Some(drag) => (drag.tab_id, std::mem::replace(&mut drag.cursor_x, x)),
            None => return,
        };
        let active_idx = match self.tab_drag_active_tab_idx(tab_id) {
            Some(idx) => idx,
            None => return,
        };

        let tabs = self.tab_items();
        // Nothing to go by until the previous swap has been painted
        if !tabs
            .iter()
            .any(|(tab_idx, active, _)| *active && *tab_idx == active_idx)
        {
            return;
        }

        // Going by the direction of travel means that tabs of differing
        // widths don't keep swapping back and forth under a resting mouse
        let neighbor_idx = if x > prior_x {
            active_idx + 1
        } else if x < prior_x && active_idx > 0 {
            active_idx - 1
        } else {
            return;
        };
        let past_middle = tabs
            .iter()
            .find(|(tab_idx, _, _)| *tab_idx == neighbor_idx)
            .map_or(false, |(_, _, item)| {
                let middle = (item.x + item.width / 2) as isize;
                if x > prior_x {
                    x > middle
                } else {
                    x < middle
                }
            });
        if past_middle {
            self.move_tab(neighbor_idx).ok();
        }
    }

    /// At the end of the drag: catches up with a quick flick
    /// that left the mouse several tabs away from the dragged tab.
    fn tab_drag_settle(&mut self, x: isize) {
        let mux = Mux::get();
        let active_idx = match mux.get_window(self.mux_window_id) {
            Some(window) => window.get_active_tab_idx(),
            None => return,
        };
        let band_top = match self.tab_bar_band() {
            Some((top, _)) => top,
            None => return,
        };
        let is_painted = self
            .tab_items()
            .iter()
            .any(|(tab_idx, active, _)| *active && *tab_idx == active_idx);
        if !is_painted {
            return;
        }
        if let Some((slot, _)) = self.tab_bar_slot_at(Point::new(x, band_top)) {
            let target = if slot > active_idx { slot - 1 } else { slot };
            if target != active_idx {
                self.move_tab(target).ok();
            }
        }
    }

    /// The other wezterm window under `point`, if any. A window of another
    /// application in front of it means that there is none.
    fn tab_drag_target_window(&self, point: ScreenPoint) -> Option<(Window, Point)> {
        let own_window = self.window.as_ref()?;
        let moves_window = self.tab_drag.as_ref()?.moves_window;
        let skip = if moves_window { Some(own_window) } else { None };
        let (window, client) = topmost_window_at(point, skip)?;
        if &window == own_window {
            return None;
        }
        front_end()
            .gui_windows()
            .iter()
            .any(|known| known.window == window)
            .then_some((window, client))
    }

    fn tab_drag_update_hover(&mut self, event: &MouseEvent) {
        let target = self.tab_drag_target_window(event.screen_coords);
        self.tab_drag_set_hover(target);
    }

    /// Keeps the insertion marker of the window under the mouse up to date
    fn tab_drag_set_hover(&mut self, target: Option<(Window, Point)>) {
        let drag = match self.tab_drag.as_mut() {
            Some(drag) => drag,
            None => return,
        };
        if drag.hover_window.as_ref() != target.as_ref().map(|(window, _)| window) {
            if let Some(prior) = drag.hover_window.take() {
                prior.notify(TermWindowNotif::Apply(Box::new(|tw| {
                    tw.tab_drop_hover(None);
                })));
            }
        }
        if let Some((window, client)) = target {
            window.notify(TermWindowNotif::Apply(Box::new(move |tw| {
                tw.tab_drop_hover(Some(client));
            })));
            drag.hover_window = Some(window);
        }
    }

    /// Runs in the window that is being hovered over
    fn tab_drop_hover(&mut self, client: Option<Point>) {
        let marker = client
            .and_then(|point| self.tab_bar_slot_at(point))
            .map(|(_, x)| x);
        if marker != self.tab_drop_marker {
            self.tab_drop_marker = marker;
            if let Some(window) = self.window.as_ref() {
                window.invalidate();
            }
        }
    }

    pub fn paint_tab_drop_marker(&mut self) -> anyhow::Result<()> {
        let x = match self.tab_drop_marker {
            Some(x) => x,
            None => return Ok(()),
        };
        let (top, bottom) = match self.tab_bar_band() {
            Some(band) => band,
            None => return Ok(()),
        };
        let color = self.palette().cursor_bg.to_linear();
        let width = MARKER_WIDTH * self.dimensions.dpi as f32 / 96.;

        let gl_state = self.render_state.as_ref().unwrap();
        let layer = gl_state.layer_for_zindex(i8::MAX)?;
        let mut layers = layer.quad_allocator();
        self.filled_rectangle(
            &mut layers,
            0,
            euclid::rect(
                (x - width / 2.).max(0.),
                top as f32,
                width,
                (bottom - top) as f32,
            ),
            color,
        )?;
        Ok(())
    }

    /// Runs in the window that the tab was dropped onto
    fn tab_drop_accept(
        &mut self,
        tab_id: TabId,
        src_mux_window_id: MuxWindowId,
        client: Point,
        tear_off: TearOff,
    ) {
        self.tab_drop_marker = None;
        let idx = match self.tab_bar_slot_at(client) {
            Some((idx, _)) => idx,
            None => {
                // Only the tab bar accepts drops, just like in a browser
                tear_off_tab(tab_id, src_mux_window_id, tear_off);
                return;
            }
        };
        self.accept_tab(tab_id, src_mux_window_id, Some(idx));
    }

    /// The menu of a tab: moves the tab into a new window of its own, as
    /// big as this one; like any new window, it opens at the mouse
    pub(crate) fn move_tab_to_new_window(&mut self, tab_id: TabId) {
        let mux = Mux::get();
        let tab = match mux.get_tab(tab_id) {
            Some(tab) => tab,
            None => return,
        };
        let alone = mux
            .get_window(self.mux_window_id)
            .map_or(true, |window| window.count_tabs() < 2);
        if alone || !tab_can_leave_window(&tab) {
            return;
        }
        self.tab_drag_cancel_overlays(tab_id);
        let builder = mux.new_empty_window(Some(mux.active_workspace()), None);
        if let Err(err) =
            mux.move_tab_to_window(tab_id, *builder, None, Some(self.terminal_size))
        {
            log::error!("moving tab {tab_id} to a new window: {err:#}");
            mux.kill_window(*builder);
        }
        // Dropping the builder is what brings up the gui window for it
        drop(builder);
    }

    /// The menu of a tab: moves the tab to the end of another window's tab
    /// bar, as a drop there would, closing this window if it was its last tab
    pub(crate) fn move_tab_to_other_window(&mut self, tab_id: TabId, dst: MuxWindowId) {
        let tab = match Mux::get().get_tab(tab_id) {
            Some(tab) => tab,
            None => return,
        };
        if !tab_can_leave_window(&tab) {
            return;
        }
        let gui = match front_end().gui_window_for_mux_window(dst) {
            Some(gui) => gui,
            None => return,
        };
        self.tab_drag_cancel_overlays(tab_id);
        let src = self.mux_window_id;
        gui.window
            .notify(TermWindowNotif::Apply(Box::new(move |term_window| {
                term_window.accept_tab(tab_id, src, None);
            })));
    }

    /// Runs in the window that takes a tab of another window: at idx, or at
    /// the end. Closes the other window if that was its last tab.
    fn accept_tab(&mut self, tab_id: TabId, src_mux_window_id: MuxWindowId, idx: Option<usize>) {
        let mux = Mux::get();
        let src_window = front_end().gui_window_for_mux_window(src_mux_window_id);
        if let Err(err) =
            mux.move_tab_to_window(tab_id, self.mux_window_id, idx, Some(self.terminal_size))
        {
            log::error!("moving tab {tab_id} into this window: {err:#}");
            return;
        }

        let src_is_empty = mux
            .get_window(src_mux_window_id)
            .map_or(false, |window| window.is_empty());
        if src_is_empty {
            // The same sequence as for closing a window. It comes before
            // the reconcile that would otherwise see a window without a
            // mux window, and repurpose it for something else.
            mux.kill_window(src_mux_window_id);
            if let Some(src_window) = src_window {
                src_window.window.close();
                front_end().forget_known_window(&src_window.window);
            }
        }

        if let Some(pane) = self.get_active_pane_or_overlay() {
            pane.focus_changed(true);
        }
        self.update_title();
        self.update_scrollbar();
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
            window.focus();
        }
    }

    /// Overlays are per window state and must not be left behind by their tab
    fn tab_drag_cancel_overlays(&mut self, tab_id: TabId) {
        self.cancel_overlay_for_tab(tab_id, None);
        if let Some(tab) = Mux::get().get_tab(tab_id) {
            for pos in tab.iter_panes_ignoring_zoom() {
                self.cancel_overlay_for_pane(pos.pane.pane_id());
            }
        }
    }

    /// Places the new window so that the mouse ends up over the same spot of
    /// the tab as it is on now, keeping it all on screen as far as possible.
    fn tab_drag_tear_off_placement(&self, event: &MouseEvent) -> TearOff {
        let (grab_x, grab_y, scale) = self.tab_drag.as_ref().map_or((0, 0, 1.), |drag| {
            (drag.grab_x, drag.start_event.coords.y, drag.scale)
        });
        // The tab is the first one of the new window, which leaves as much
        // room to the left of its tabs as this one: on macOS, that is where
        // the window buttons are
        let first_tab_x = self
            .tab_items()
            .first()
            .map_or(0, |(_, _, item)| item.x as isize);
        let mut x = event.screen_coords.x - to_screen(first_tab_x + grab_x, scale);
        let mut y = event.screen_coords.y - to_screen(grab_y, scale);

        // A maximized window is no indication of a sensible size for a new one
        let size = if self.is_maximized() {
            Some(self.config.initial_size(
                self.dimensions.dpi as u32,
                Some((
                    self.render_metrics.cell_size.width as usize,
                    self.render_metrics.cell_size.height as usize,
                )),
            ))
        } else {
            None
        };
        let (width, height) = match size {
            Some(size) => (size.pixel_width as isize, size.pixel_height as isize),
            None => (
                self.dimensions.pixel_width as isize,
                self.dimensions.pixel_height as isize,
            ),
        };
        let (width, height) = (to_screen(width, scale), to_screen(height, scale));

        // Keep it on the monitor that it was dropped on. The virtual screen
        // alone won't do: it also spans the gaps between unaligned monitors.
        if let Some(screens) = Connection::get().and_then(|conn| conn.screens().ok()) {
            let area = screens
                .by_name
                .values()
                .map(|screen| screen.rect)
                .find(|rect| rect.contains(event.screen_coords))
                .unwrap_or(screens.virtual_rect);
            x = x.min(area.max_x() - width).max(area.min_x());
            y = y.min(area.max_y() - height).max(area.min_y());
        }

        TearOff {
            top_left: ScreenPoint::new(x, y),
            size,
        }
    }

    #[cfg(windows)]
    fn tab_drag_update_ghost(&mut self, event: &MouseEvent) {
        let cell_width = self.render_metrics.cell_size.width as i32;
        let height = self.tab_bar_band().map_or(
            self.render_metrics.cell_size.height as i32,
            |(top, bottom)| (bottom - top) as i32,
        );
        let needs_ghost = self.tab_drag.as_ref().map_or(false, |d| d.ghost.is_none());
        let colors = needs_ghost.then(|| {
            let palette = self.palette();
            (
                palette.background.to_srgb_u8(),
                palette.foreground.to_srgb_u8(),
            )
        });

        let drag = match self.tab_drag.as_mut() {
            Some(drag) => drag,
            None => return,
        };
        if let Some(((bg_r, bg_g, bg_b, _), (fg_r, fg_g, fg_b, _))) = colors {
            let title = Mux::get()
                .get_tab(drag.tab_id)
                .and_then(|tab| tab.get_active_pane())
                .map_or_else(String::new, |pane| pane.get_title());
            drag.ghost = ::window::DragGhost::new(
                &title,
                cell_width * GHOST_WIDTH_CELLS as i32,
                height,
                height * 5 / 9,
                (bg_r, bg_g, bg_b),
                (fg_r, fg_g, fg_b),
            );
        }
        if let Some(ghost) = drag.ghost.as_ref() {
            ghost.move_to(ScreenPoint::new(
                event.screen_coords.x - drag.grab_x,
                event.screen_coords.y - (height / 2) as isize,
            ));
        }
    }

    #[cfg(not(windows))]
    fn tab_drag_update_ghost(&mut self, _event: &MouseEvent) {}
}
