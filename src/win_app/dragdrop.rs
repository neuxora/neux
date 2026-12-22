use super::*;

/// OLE drop target: files (CF_HDROP) and text/URLs (CF_UNICODETEXT) land on the Shelf.
#[implement(IDropTarget)]
pub(super) struct OverlayDropTarget {
    pub(super) accepting: Cell<bool>,
}

impl IDropTarget_Impl for OverlayDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Option<&IDataObject>,
        _key: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let has = pdataobj.is_some_and(drop_has_payload);
        let ok = has
            && with_app(|app| {
                if app.dragging_out {
                    return false;
                }
                app.begin_drop_hover();
                true
            })
            .unwrap_or(false);
        self.accepting.set(ok);
        unsafe { *pdweffect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        Ok(())
    }

    fn DragOver(
        &self,
        _key: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let e = if self.accepting.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        unsafe { *pdweffect = e };
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        if self.accepting.replace(false) {
            with_app(|app| app.end_drop_hover());
        }
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Option<&IDataObject>,
        _key: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let accepted = self.accepting.replace(false);
        let payload = if accepted {
            pdataobj.map(extract_drop_payload).unwrap_or_default()
        } else {
            DropPayload::default()
        };
        if accepted {
            with_app(|app| app.finish_drop(payload));
        }
        unsafe { *pdweffect = if accepted { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        Ok(())
    }
}

pub(super) fn set_dragging_out(v: bool) {
    with_app(|a| {
        a.dragging_out = v;
        if !v {
            a.render_frame();
        }
    });
}

impl AppState {
    /// OLE DragEnter: auto-expand, jump to the shelf page, show the drop zone.
    pub(super) fn begin_drop_hover(&mut self) {
        self.drop_active = true;
        self.drop_restore = Some((self.active_page_idx, self.overlay_state.is_expanded()));
        self.shelf_tab = 0;
        if let Some(i) = self.visible_pages().iter().position(|p| p == "shelf") {
            self.active_page_idx = i;
        }
        self.pointer_inside = true;
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_HOVER_CLOSE);
        }
        self.set_expanded(true);
        self.render_frame();
    }

    /// OLE DragLeave: revert page / expansion.
    pub(super) fn end_drop_hover(&mut self) {
        self.drop_active = false;
        if let Some((idx, was_expanded)) = self.drop_restore.take() {
            self.active_page_idx = idx;
            if !was_expanded {
                self.set_expanded(false);
            }
        }
        self.pointer_inside = false;
        self.render_frame();
    }

    /// OLE Drop: shelve files or text/URL; stay expanded on the shelf page.
    pub(super) fn finish_drop(&mut self, payload: DropPayload) {
        self.drop_active = false;
        self.drop_restore = None;
        if !payload.files.is_empty() {
            let _ = self.shelf.add_files(&self.bus, payload.files);
        } else if let Some(t) = payload.text {
            let _ = self.shelf.add_text(&self.bus, t, None);
        }
        self.pointer_inside = true;
        self.render_frame();
    }
}
