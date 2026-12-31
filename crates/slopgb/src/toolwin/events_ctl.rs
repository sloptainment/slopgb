// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! Event Viewer and Event Viewer Settings window control helpers on
//! [`ToolWindows`]. Split out of `toolwin.rs` to keep each file under the
//! 1000-line cap.

use super::*;
use crate::input::Action;
use crate::windows::events;

impl ToolWindows {
    /// Seed a newly created Event Viewer or Settings state with the shared
    /// [`events::EventSettings`].
    pub(super) fn seed_event_state(&self, state: &mut WinState) {
        match state {
            WinState::Events(event_state) => {
                event_state.settings = self.event_settings.clone();
            }
            WinState::EventSettings(settings_state) => {
                settings_state.settings = self.event_settings.clone();
            }
            _ => {}
        }
    }

    /// Close the companion Settings window when the Event Viewer itself closes.
    pub(super) fn close_event_settings_if_open(&mut self) {
        if let Some(settings_id) = self.reg.id_of(ToolWindow::EventViewerSettings) {
            self.views.remove(&settings_id);
            self.reg.forget(settings_id);
        }
    }

    /// Copy updated Event Viewer settings to any open Event Viewer window and
    /// schedule a redraw.
    pub(super) fn push_event_settings(&mut self, new_settings: events::EventSettings) {
        self.event_settings = new_settings.clone();
        if let Some(viewer_id) = self.reg.id_of(ToolWindow::EventViewer)
            && let Some(viewer) = self.views.get_mut(&viewer_id)
        {
            if let WinState::Events(event_state) = &mut viewer.state {
                event_state.settings = new_settings;
                event_state.table_scroll = 0;
            }
            viewer.window.request_redraw();
        }
    }

    /// Handle a left-click inside the Event Viewer window.
    pub(super) fn handle_event_viewer_click(
        &mut self,
        id: WindowId,
        gb: &GameBoy,
        px: i32,
        py: i32,
    ) -> Option<MenuOutcome> {
        let view = self.views.get_mut(&id)?;
        let area = view.area();
        let WinState::Events(event_state) = &mut view.state else {
            return None;
        };
        let (frame_opt, _) = events::render::select_frame(gb, event_state.settings.frame_choice);
        match events::on_click(event_state, frame_opt, area, px, py) {
            events::EventClickAction::ToggleSettingsWindow => Some(MenuOutcome::Command(
                Action::ToggleTool(ToolWindow::EventViewerSettings),
            )),
            events::EventClickAction::Redraw => {
                view.window.request_redraw();
                None
            }
            events::EventClickAction::None => None,
        }
    }

    /// Handle a left-click inside the Event Viewer Settings window.
    pub(super) fn handle_event_settings_click(&mut self, id: WindowId, px: i32, py: i32) {
        let mut updated_settings: Option<events::EventSettings> = None;
        if let Some(view) = self.views.get_mut(&id) {
            let area = view.area();
            if let WinState::EventSettings(settings_state) = &mut view.state
                && events::settings::on_click(settings_state, area, px, py)
            {
                updated_settings = Some(settings_state.settings.clone());
                view.window.request_redraw();
            }
        }
        if let Some(new_settings) = updated_settings {
            self.push_event_settings(new_settings);
        }
    }
}
