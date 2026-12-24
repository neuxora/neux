//! Quick Notes page: composer, selected note and its two actions on the left; saved notes on a
//! soft group on the right (`NoteSelect(i)` / `NoteDelete(i)`).

use crate::render::compositor::{rect, Align, NativeCompositor, PillRect};
use crate::render::icons::Icon;
use crate::render::motion::MotionPreset;
use crate::render::pages::common::{
    card, draw_text_field, empty_state, icon_button, pill_button, put_text, round_button, row_hover, scroll_window,
    Glyph, Ui,
};
use crate::render::pages::PageAction;
use crate::render::text_input::TextBuffer;
use crate::render::tokens::{colors, header_layout as hl, TextStyle};
use crate::render::ui_expanded::{truncate_chars, ExpandedHitTargets, ExpandedViewModel, HitRect};
use crate::services::notes::NoteItem;

pub struct NotesView<'a> {
    pub items: &'a [NoteItem],
    pub selected_idx: usize,
    pub input: &'a TextBuffer,
    pub input_focused: bool,
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn draw(
    comp: &NativeCompositor,
    pill: &PillRect,
    view: &NotesView<'_>,
    vm: &ExpandedViewModel<'_>,
    alpha: f32,
    content_top: f32,
    content_bottom: f32,
    hits: &mut ExpandedHitTargets,
) {
    let ui = Ui::from_vm(vm);
    let left = pill.left + hl::SIDE_PAD;
    let right = pill.right() - hl::SIDE_PAD;
    let l_right = left + (right - left).max(200.0) * 0.46;
    let list = HitRect::new(l_right + 16.0, content_top + 2.0, right, content_bottom - 4.0);
    let y0 = (list.top + list.bottom) * 0.5 - 54.0;

    // Composer: the field gives way to a round Add button once there is something to save.
    let has_text = !view.input.is_empty();
    let grow = ui.spring("notes.add.w", has_text as u8 as f32, MotionPreset::Content).clamp(0.0, 1.0);
    let field_r = HitRect::new(left, y0, l_right - 34.0 * grow, y0 + 28.0);
    draw_text_field(comp, field_r, "New note", view.input, view.input_focused, alpha);
    hits.page_actions.push((PageAction::NoteField, field_r));
    if has_text {
        let add_r = HitRect::new(l_right - 28.0, y0, l_right, y0 + 28.0);
        round_button(comp, &ui, "notes.add", add_r, Glyph::Icon(Icon::Add), Some(colors::YELLOW), alpha * grow);
        hits.page_actions.push((PageAction::NoteAdd, add_r));
    }

    let sel_idx = view.selected_idx.min(view.items.len().saturating_sub(1));
    let selected = view.items.get(sel_idx);
    comp.text_wrapped(
        selected.map_or("Save a thought, then copy it or ask Neux about it.", |n| n.text.as_str()),
        TextStyle::Body,
        rect(left + 2.0, y0 + 36.0, l_right, y0 + 70.0),
        if selected.is_some() { colors::TEXT_PRIMARY } else { colors::TEXT_SECONDARY }.fade(alpha),
        Align::Leading,
    );

    let bw = (l_right - left - 8.0) * 0.5;
    let copy_r = HitRect::new(left, y0 + 80.0, left + bw, y0 + 108.0);
    let ask_r = HitRect::new(l_right - bw, copy_r.top, l_right, copy_r.bottom);
    let dim = if selected.is_some() { alpha } else { alpha * 0.45 };
    pill_button(comp, &ui, "notes.copy", copy_r, Some(Icon::Copy), "Copy", None, dim);
    pill_button(comp, &ui, "notes.ask", ask_r, Some(Icon::Sparkle), "Ask Neux", None, dim);
    if selected.is_some() {
        hits.page_actions.push((PageAction::NoteCopy(sel_idx), copy_r));
        hits.page_actions.push((PageAction::NoteAsk(sel_idx), ask_r));
    }

    // Saved notes.
    if view.items.is_empty() {
        empty_state(comp, list, Icon::Notes, "No Notes", "Saved notes appear here", colors::TEXT_SECONDARY, alpha);
        return;
    }
    card(comp, list, 14.0, 0.0, alpha);
    let (il, ir, it) = (list.left + 6.0, list.right - 6.0, list.top + 6.0);
    let row_h = 26.0;
    let rows = (((list.bottom - 6.0 - it) / row_h).floor().max(1.0) as usize).min(4);
    let shown = view.items.len().min(rows);
    let (start, max) = scroll_window(vm.list_scroll, view.items.len(), shown);
    hits.scroll_area = Some((HitRect::new(il, it, ir, it + shown as f32 * row_h), max));
    for (i, item) in view.items.iter().enumerate().skip(start).take(shown) {
        let slot = i - start;
        let y = it + slot as f32 * row_h;
        let row_r = HitRect::new(il, y, ir, y + row_h);
        let is_sel = i == sel_idx;
        if is_sel {
            comp.fill_squircle((row_r.left, row_r.top, row_r.right, row_r.bottom), 9.0, colors::FILL_HOVER.fade(alpha));
        }
        let hover = row_hover(comp, &ui, &format!("notes.row{slot}"), row_r, if is_sel { 0.0 } else { alpha });
        let del_r = HitRect::new(ir - 23.0, y + 3.0, ir - 3.0, y + row_h - 3.0);
        hits.page_actions.push((PageAction::NoteSelect(i), HitRect::new(il, y, del_r.left - 2.0, y + row_h)));
        let show_del = hover > 0.15;
        put_text(
            comp,
            &truncate_chars(&item.text, 60),
            TextStyle::Body,
            HitRect::new(il + 9.0, y, if show_del { del_r.left - 4.0 } else { ir - 8.0 }, y + row_h),
            if is_sel { colors::TEXT_PRIMARY } else { colors::TEXT_SECONDARY },
            Align::Leading,
            alpha,
        );
        if show_del {
            icon_button(comp, &ui, &format!("notes.del{slot}"), del_r, Icon::Close, 10.0, alpha * hover);
            hits.page_actions.push((PageAction::NoteDelete(i), del_r));
        }
    }
}
