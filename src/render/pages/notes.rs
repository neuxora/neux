//! Quick Notes page — compact 452 x 176 2-column layout with faint vertical hairline:
//! Left column: quick input field (`NoteField`) + `+` add button (`NoteAdd`) + 2 action pills
//! (`Copy` -> `NoteCopy(idx)`, `Ask Xarr` -> `NoteAsk(idx)`).
//! Right column: 1px-bordered dark card (`r=14`) listing up to 4 saved notes (`NoteSelect(i)` /
//! `NoteDelete(i)`), or centered muted "No notes yet.".

use crate::render::compositor::{squircle_path, Align, LayerFx, NativeCompositor, PillRect};
use crate::render::icons::{self, Icon};
use crate::render::motion::MotionPreset;
use crate::render::pages::common::{
    draw_text_field, icon_button, is_hot, mix, put_text, row_hover, scroll_window, separator, Ui,
};
use crate::render::pages::PageAction;
use crate::render::text_input::TextBuffer;
use crate::render::tokens::{colors, expanded_layout as el, header_layout as hl, Rgba, TextStyle};
use crate::render::ui_expanded::{truncate_chars, ExpandedHitTargets, ExpandedViewModel, HitRect};
use crate::services::notes::NoteItem;

const TEAL: Rgba = Rgba::hex(0x2DD4BF, 1.0);
const CARD_FILL: Rgba = Rgba::hex(0xFFFFFF, 0.04);
const CARD_BORDER: Rgba = Rgba::hex(0xFFFFFF, 0.10);
const PILL_FILL: Rgba = Rgba::hex(0xFFFFFF, 0.05);
const PILL_BORDER: Rgba = Rgba::hex(0xFFFFFF, 0.14);
const HAIRLINE: Rgba = Rgba::hex(0xFFFFFF, 0.10);

pub struct NotesView<'a> {
    pub items: &'a [NoteItem],
    pub selected_idx: usize,
    pub input: &'a TextBuffer,
    pub input_focused: bool,
}

fn draw_bordered_card(
    comp: &NativeCompositor,
    r: (f32, f32, f32, f32),
    radius: f32,
    fill: Rgba,
    border: Rgba,
    alpha: f32,
) {
    comp.fill_squircle(r, radius, fill.fade(alpha));
    let bc = border.fade(alpha);
    if bc.a > 0.003 {
        if let Ok(g) = comp.path_geometry(&squircle_path((r.0 + 0.5, r.1 + 0.5, r.2 - 0.5, r.3 - 0.5), [radius; 4], 0.0)) {
            if let Ok(b) = comp.create_brush(bc.to_d2d()) {
                unsafe {
                    comp.d2d_ctx.DrawGeometry(&g, &b, 1.0, None);
                }
            }
        }
    }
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
    let total_w = (right - left).max(200.0);
    let h = (content_bottom - content_top).max(88.0);
    let y0 = content_top + ((h - 96.0) * 0.5).max(2.0);

    let div_x = left + total_w * 0.46;
    let l_right = div_x - 10.0;
    let card_l = div_x + 10.0;
    let card_top = content_top + 4.0;
    let card_bottom = content_bottom - 5.0;

    // Faint 1px vertical hairline divider.
    comp.fill_squircle(
        (div_x, y0 + 2.0, div_x + 1.0, (y0 + 94.0).min(content_bottom - 4.0)),
        0.0,
        HAIRLINE.fade(alpha),
    );

    // ---- Left column: micro-header, quick input + add button, preview, Copy + Ask Xarr pills
    put_text(
        comp,
        "QUICK NOTE",
        TextStyle::Caption,
        HitRect::new(left, y0, l_right, y0 + 14.0),
        colors::TEXT_TERTIARY,
        Align::Leading,
        alpha,
    );

    let field_y = y0 + 18.0;
    let field_h = 26.0;
    let add_sz = 26.0;
    let field_r = HitRect::new(left, field_y, l_right - add_sz - 6.0, field_y + field_h);
    let add_r = HitRect::new(l_right - add_sz, field_y, l_right, field_y + add_sz);

    draw_text_field(comp, field_r, "Jot a note...", view.input, view.input_focused, alpha);
    hits.page_actions.push((PageAction::NoteField, field_r));

    let has_text = !view.input.is_empty();
    let ah = ui.hover_t("notes.add", add_r);
    let ap = ui.spring("notes.add.p", is_hot(ui.press, add_r) as u8 as f32, MotionPreset::Press);
    let a_scale = 1.0 - (1.0 - el::PRESS_SCALE) * ap.clamp(0.0, 1.2);
    let a_center = ((add_r.left + add_r.right) * 0.5, (add_r.top + add_r.bottom) * 0.5);
    comp.with_layer(LayerFx::new(1.0, a_scale, (0.0, 0.0), 0.0, a_center), |c| {
        let bg = if has_text {
            mix(TEAL, colors::TEXT_PRIMARY, 0.16 * ah)
        } else {
            mix(PILL_FILL, colors::FILL_HOVER, ah)
        };
        let bd = if has_text { TEAL.with_alpha(0.75) } else { PILL_BORDER };
        draw_bordered_card(c, (add_r.left, add_r.top, add_r.right, add_r.bottom), add_sz * 0.5, bg, bd, alpha);
        let ink = if has_text { colors::ISLAND_BG } else { mix(colors::TEXT_SECONDARY, colors::TEXT_PRIMARY, ah) };
        icons::draw(c, Icon::Add, a_center, 12.0, ink, alpha);
    });
    hits.page_actions.push((PageAction::NoteAdd, add_r));

    let has_sel = !view.items.is_empty();
    let sel_idx = if has_sel { view.selected_idx.min(view.items.len() - 1) } else { 0 };
    let preview = if has_sel {
        truncate_chars(&view.items[sel_idx].text, 28)
    } else {
        "Save a thought or ask Xarr".to_string()
    };
    put_text(
        comp,
        &preview,
        TextStyle::Caption,
        HitRect::new(left, y0 + 49.0, l_right, y0 + 63.0),
        if has_sel { colors::TEXT_SECONDARY } else { colors::TEXT_TERTIARY },
        Align::Leading,
        alpha,
    );

    // 2 compact action pills: [Copy] [Ask Xarr]
    let btn_y = y0 + 68.0;
    let btn_h = 26.0;
    let gap = 6.0;
    let bw = ((l_right - left - gap) * 0.5).max(72.0);
    let copy_r = HitRect::new(left, btn_y, left + bw, btn_y + btn_h);
    let ask_r = HitRect::new(copy_r.right + gap, btn_y, (copy_r.right + gap + bw).min(l_right), btn_y + btn_h);
    let dim = if has_sel { 1.0 } else { 0.45 };

    // Pill 1: Copy
    let ch = ui.hover_t("notes.copy", copy_r);
    let cp = ui.spring("notes.copy.p", is_hot(ui.press, copy_r) as u8 as f32, MotionPreset::Press);
    let c_scale = 1.0 - (1.0 - el::PRESS_SCALE) * cp.clamp(0.0, 1.2);
    let c_center = ((copy_r.left + copy_r.right) * 0.5, (copy_r.top + copy_r.bottom) * 0.5);
    comp.with_layer(LayerFx::new(1.0, c_scale, (0.0, 0.0), 0.0, c_center), |c| {
        let bg = mix(PILL_FILL, colors::FILL_HOVER, ch * dim);
        draw_bordered_card(c, (copy_r.left, copy_r.top, copy_r.right, copy_r.bottom), btn_h * 0.5, bg, PILL_BORDER, alpha * dim);
        icons::draw(c, Icon::Copy, (copy_r.left + 13.0, c_center.1), 11.0, colors::TEXT_PRIMARY, alpha * dim);
        put_text(
            c,
            "Copy",
            TextStyle::Caption,
            HitRect::new(copy_r.left + 23.0, copy_r.top, copy_r.right - 4.0, copy_r.bottom),
            colors::TEXT_PRIMARY,
            Align::Leading,
            alpha * dim,
        );
    });
    if has_sel {
        hits.page_actions.push((PageAction::NoteCopy(sel_idx), copy_r));
    }

    // Pill 2: Ask Xarr
    let kh = ui.hover_t("notes.ask", ask_r);
    let kp = ui.spring("notes.ask.p", is_hot(ui.press, ask_r) as u8 as f32, MotionPreset::Press);
    let k_scale = 1.0 - (1.0 - el::PRESS_SCALE) * kp.clamp(0.0, 1.2);
    let k_center = ((ask_r.left + ask_r.right) * 0.5, (ask_r.top + ask_r.bottom) * 0.5);
    comp.with_layer(LayerFx::new(1.0, k_scale, (0.0, 0.0), 0.0, k_center), |c| {
        let bg = mix(TEAL.with_alpha(0.14), TEAL.with_alpha(0.24), kh * dim);
        let bd = TEAL.with_alpha(0.36);
        draw_bordered_card(c, (ask_r.left, ask_r.top, ask_r.right, ask_r.bottom), btn_h * 0.5, bg, bd, alpha * dim);
        icons::draw(c, Icon::Sparkle, (ask_r.left + 13.0, k_center.1), 11.0, TEAL, alpha * dim);
        put_text(
            c,
            "Ask Xarr",
            TextStyle::Caption,
            HitRect::new(ask_r.left + 23.0, ask_r.top, ask_r.right - 4.0, ask_r.bottom),
            colors::TEXT_PRIMARY,
            Align::Leading,
            alpha * dim,
        );
    });
    if has_sel {
        hits.page_actions.push((PageAction::NoteAsk(sel_idx), ask_r));
    }

    // ---- Right column: 1px-bordered dark card listing saved notes
    draw_bordered_card(comp, (card_l, card_top, right, card_bottom), 14.0, CARD_FILL, CARD_BORDER, alpha);

    let il = card_l + 8.0;
    let ir = right - 8.0;
    let it = card_top + 6.0;
    let ib = card_bottom - 6.0;

    if view.items.is_empty() {
        let cx = (il + ir) * 0.5;
        let cy = (it + ib) * 0.5;
        comp.fill_squircle((cx - 16.0, cy - 24.0, cx + 16.0, cy + 8.0), 9.0, Rgba::hex(0xFFFFFF, 0.12 * alpha));
        icons::draw(comp, Icon::Document, (cx, cy - 8.0), 16.0, colors::ISLAND_BG.with_alpha(0.75), alpha);
        put_text(
            comp,
            "No notes yet.",
            TextStyle::Body,
            HitRect::new(il, cy + 12.0, ir, cy + 28.0),
            colors::TEXT_TERTIARY,
            Align::Center,
            alpha,
        );
        return;
    }

    let row_h = 24.0;
    let max_rows = (((ib - it) / row_h).floor().max(1.0) as usize).min(4);
    let shown = view.items.len().min(max_rows);
    let (start, max) = scroll_window(vm.list_scroll, view.items.len(), shown);
    hits.scroll_area = Some((HitRect::new(il, it, ir, it + shown as f32 * row_h), max));
    for (i, item) in view.items.iter().enumerate().skip(start).take(shown) {
        let slot = i - start;
        let y = it + slot as f32 * row_h;
        let row_r = HitRect::new(il, y, ir, y + row_h);
        let selected = i == sel_idx;
        if selected {
            comp.fill_squircle((row_r.left, row_r.top, row_r.right, row_r.bottom), 8.0, TEAL.with_alpha(0.14 * alpha));
        }
        let h_amt = row_hover(comp, &ui, &format!("notes.row{slot}"), row_r, alpha);
        let del_r = HitRect::new(ir - 20.0, y + 2.0, ir, y + row_h - 2.0);
        let sel_r = HitRect::new(il, y, del_r.left - 2.0, y + row_h);
        hits.page_actions.push((PageAction::NoteSelect(i), sel_r));

        let dot_col = if selected { TEAL } else { colors::TEXT_TERTIARY };
        comp.fill_squircle((il + 5.0, y + row_h * 0.5 - 2.5, il + 10.0, y + row_h * 0.5 + 2.5), 2.5, dot_col.fade(alpha));
        put_text(
            comp,
            &truncate_chars(&item.text, 26),
            TextStyle::Body,
            HitRect::new(il + 16.0, y, del_r.left - 4.0, y + row_h),
            if selected { colors::TEXT_PRIMARY } else { colors::TEXT_SECONDARY },
            Align::Leading,
            alpha,
        );

        let del_alpha = if selected { 0.85 } else { h_amt };
        if del_alpha > 0.15 {
            icon_button(comp, &ui, &format!("notes.del{slot}"), del_r, Icon::Close, 10.0, alpha * del_alpha);
            hits.page_actions.push((PageAction::NoteDelete(i), del_r));
        }

        if slot + 1 < shown {
            separator(comp, il + 16.0, ir - 4.0, y + row_h - 0.5, alpha);
        }
    }
}
