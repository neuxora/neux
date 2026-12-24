use super::*;

const SWITCHER_FADE_SECS: f32 = 0.12;

/// Windows Settings -> Accessibility -> Animation effects.
#[cfg(windows)]
fn system_animations_enabled() -> bool {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut on = BOOL(1);
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut BOOL as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_err() || on.as_bool()
}

#[cfg(not(windows))]
fn system_animations_enabled() -> bool {
    true
}

impl DockApp {
    pub(super) fn render_detached_media_window(
        &mut self,
        gpu: &GpuContext,
        dt: f32,
        elapsed_secs: f32,
        sheen: f32,
    ) {
        let Some(dm) = self.detached_media.as_mut() else {
            return;
        };

        // Keep dragging ultra-responsive even if cursor outruns WM_MOUSEMOVE
        if dm.dragging {
            if let Some((gx, gy)) = get_cursor_pos_px() {
                let nx = dm.drag_start_win_px.0 + (gx - dm.drag_start_cursor_px.0);
                let ny = dm.drag_start_win_px.1 + (gy - dm.drag_start_cursor_px.1);
                if (nx - dm.x_px).abs() > 1 || (ny - dm.y_px).abs() > 1 {
                    dm.drag_moved = true;
                    dm.x_px = nx;
                    dm.y_px = ny;
                    dm.window.set_position(nx, ny);
                    self.detached_media_pos_px = Some((nx, ny));
                }
            }
        }

        if (1.0 - dm.open_anim).abs() > 0.002 || dm.open_vel.abs() > 0.01 {
            let mut rem = dt.clamp(0.0, 0.05);
            while rem > 0.0 {
                let step = rem.min(0.004);
                let accel = 320.0 * (1.0 - dm.open_anim) - 25.0 * dm.open_vel;
                dm.open_vel += accel * step;
                dm.open_anim += dm.open_vel * step;
                rem -= step;
            }
        } else {
            dm.open_anim = 1.0;
            dm.open_vel = 0.0;
        }

        let Some(model) = self.widgets.build_popup("media") else {
            return;
        };
        let scale = dm.monitor.scale_factor.max(1.0);
        let pad_px = POPUP_SHADOW_PAD_LOGICAL * scale;
        let res_px = [dm.width_px as f32, dm.height_px as f32];
        let panel_w_px = dm.logical_size[0] * scale;
        let panel_h_px = dm.logical_size[1] * scale;

        let popup_theme = PopupTheme::from_glass_config(&self.config.glass);
        let cursor_popup_local = dm
            .cursor_local_logical
            .map(|[cx, cy]| [cx - POPUP_SHADOW_PAD_LOGICAL, cy - POPUP_SHADOW_PAD_LOGICAL]);
        let layout = build_detached_media_layout(&model, &popup_theme, cursor_popup_local);
        let dl = &layout.draw_list;

        let mut glass_params = themes::build_glass_params(
            &self.config.glass,
            res_px,
            [pad_px, pad_px],
            [panel_w_px, panel_h_px],
            popup_theme.corner_radius * scale,
        );
        glass_params.tint_rgba = [0.11, 0.12, 0.14, 0.78];
        glass_params.time = elapsed_secs;
        glass_params.opacity = 0.78 * dm.open_anim;
        glass_params.rim_intensity = glass_params.rim_intensity.max(0.38);

        let pal = self.media_ambient_palette;
        let extra = GlassExtendedParams {
            mode: glass_mode::SOLID_MATTE,
            ambient_strength: 0.24,
            ambient_stop0: pal.primary,
            ambient_stop1: pal.secondary,
            ambient_stop2: pal.accent,
            sheen_strength: sheen.max(0.35),
            ..GlassExtendedParams::default()
        };

        let mut solid_quads: Vec<UiQuad> = Vec::with_capacity(dl.quads.len() + 1);
        solid_quads.push(
            UiQuad::solid(
                [pad_px, pad_px],
                [panel_w_px, panel_h_px],
                [0.0, 0.0, 0.0, 0.0],
                popup_theme.corner_radius * scale,
            )
            .with_border(1.0 * scale, [1.0, 1.0, 1.0, 0.14 * dm.open_anim]),
        );
        for (idx, q) in dl.quads.iter().enumerate() {
            if idx == 0 {
                continue;
            }
            let mut sq = *q;
            sq.pos = [q.pos[0] * scale + pad_px, q.pos[1] * scale + pad_px];
            sq.size = [q.size[0] * scale, q.size[1] * scale];
            sq.corner_radius *= scale;
            sq.border_width *= scale;
            sq.color[3] *= dm.open_anim;
            sq.border_color[3] *= dm.open_anim;
            solid_quads.push(sq);
        }

        let mut batches: Vec<UiDrawBatch> =
            Vec::with_capacity(dl.texts.len() + dl.icons.len() + 4);
        if !solid_quads.is_empty() {
            batches.push(UiDrawBatch::solid(solid_quads));
        }

        // Live SMTC album art (or crisp SF fallback)
        if let Some(rect) = layout.use_media_album_art_rect {
            let rx = rect.x * scale + pad_px;
            let ry = rect.y * scale + pad_px;
            let rw = (rect.width * scale).max(20.0);
            let rh = (rect.height * scale).max(20.0);
            if let Some((tex_id, aw, ah, bgra)) = &self.media_album_art {
                if !dm.ui.has_texture(*tex_id) {
                    dm.ui.upload_texture_bgra(gpu, *tex_id, *aw, *ah, bgra);
                }
                let mut q = UiQuad::textured(
                    [rx, ry],
                    [rw, rh],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    14.0 * scale,
                );
                q.color[3] = dm.open_anim;
                batches.push(UiDrawBatch::textured(*tex_id, vec![q]));
            } else {
                let icon_px = (rw.min(rh) * 0.44).round().clamp(16.0, 36.0) as u32;
                push_sf_icon_centered(
                    gpu,
                    &mut dm.ui,
                    self.icon_rasterizer.as_mut(),
                    SfIconKind::MediaMusic,
                    icon_px,
                    [0.92, 0.94, 0.98, 0.85 * dm.open_anim],
                    [rx, ry, rw, rh],
                    &mut batches,
                );
            }
        }

        // Borderless vector transport + dock-back glyphs
        for icon in &dl.icons {
            let mut color = icon.color;
            color[3] *= dm.open_anim;
            let rx = icon.rect.x * scale + pad_px;
            let ry = icon.rect.y * scale + pad_px;
            let rw = (icon.rect.width * scale).max(12.0);
            let rh = (icon.rect.height * scale).max(12.0);
            let icon_px = rw.min(rh).round().clamp(12.0, 64.0) as u32;
            push_sf_icon_centered(
                gpu,
                &mut dm.ui,
                self.icon_rasterizer.as_mut(),
                icon.kind,
                icon_px,
                color,
                [rx, ry, rw, rh],
                &mut batches,
            );
        }

        // DirectWrite title, artist, scrubber time labels, and live synced lyrics
        for item in &dl.texts {
            let mut color = item.color;
            color[3] *= dm.open_anim;
            let align = match item.align {
                PopupTextAlign::Left => TextAlign::Left,
                PopupTextAlign::Center => TextAlign::Center,
                PopupTextAlign::Right => TextAlign::Right,
            };
            let weight = match item.weight {
                PopupTextWeight::Regular => FontWeight::Regular,
                PopupTextWeight::Medium => FontWeight::Medium,
                PopupTextWeight::SemiBold => FontWeight::SemiBold,
                PopupTextWeight::Bold => FontWeight::Bold,
            };
            let rx = item.rect.x * scale + pad_px;
            let ry = item.rect.y * scale + pad_px;
            let rw = (item.rect.width * scale).max(16.0);
            let rh = (item.rect.height * scale).max(14.0);
            let style = TextStyle::new(item.font_size * scale)
                .weight(weight)
                .align(align)
                .color(color)
                .max_size(rw, rh)
                .ellipsis(item.ellipsis);
            push_rasterized_text(
                gpu,
                &mut dm.ui,
                self.text_rasterizer.as_mut(),
                &item.text,
                &style,
                [rx, ry, rw, rh],
                align,
                &mut batches,
            );
        }

        let frame = match dm.surface_host.surface().get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                dm.surface_host
                    .surface()
                    .configure(gpu.device(), &dm.surface_cfg);
                dm.surface_host.commit();
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("neux_dock_detached_media_encoder"),
            });
        dm.glass
            .render_extended(gpu, &mut encoder, &view, &glass_params, &extra);
        dm.ui
            .render_batches(gpu, &mut encoder, &view, res_px, &batches);
        gpu.queue().submit(std::iter::once(encoder.finish()));
        gpu.queue().present(frame);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_switcher_window(
        &mut self,
        gpu: &GpuContext,
        elapsed_secs: f32,
        sheen: f32,
        accent: [f32; 4],
        fg_text: [f32; 4],
    ) {
        let Some(sw) = self.switcher_window.as_mut() else {
            return;
        };
        let scale = sw.scale;
        let anim = if system_animations_enabled() {
            let t = (self.switcher_shown_at.elapsed().as_secs_f32() / SWITCHER_FADE_SECS).min(1.0);
            1.0 - (1.0 - t).powi(3)
        } else {
            1.0
        };
        self.switcher.set_thumbnail_opacity(anim);
        let res_px = [sw.width_px as f32, sw.height_px as f32];

        let layout = self.switcher.layout().clone();
        let window = layout.window_rect();
        let palette = themes::palette_for(self.config.glass.theme);
        let contrast = themes::contrast_tokens(self.config.glass.theme);
        // Same corners, optics and sheen as the Dock bar.
        let corner = self
            .surfaces
            .values()
            .next()
            .map_or(22.0, |s| s.last_layout.corner_radius);
        let mut glass_params = themes::build_panel_glass_params(
            &self.config.glass,
            res_px,
            [
                (layout.panel_rect.x - window.x) * scale,
                (layout.panel_rect.y - window.y) * scale,
            ],
            [layout.panel_rect.w * scale, layout.panel_rect.h * scale],
            corner * scale,
        );
        glass_params.time = elapsed_secs;
        glass_params.opacity *= anim;
        glass_params.shadow_strength *= anim;
        let extra = GlassExtendedParams {
            mode: if palette.is_matte {
                glass_mode::SOLID_MATTE
            } else {
                glass_mode::LIQUID
            },
            ambient_strength: 0.14,
            sheen_strength: sheen,
            ..GlassExtendedParams::default()
        };

        let selected = self.switcher.selected_index();
        let hovered = self.switcher.hovered_index();
        let accent_bgra = [
            (accent[2] * 255.0).round() as u8,
            (accent[1] * 255.0).round() as u8,
            (accent[0] * 255.0).round() as u8,
            255u8,
        ];
        let (ox, oy) = (window.x, window.y);
        let mut quads = Vec::new();
        let mut content_batches = Vec::new();

        for tile in &layout.tiles {
            let tx = (tile.tile_rect.x - ox) * scale;
            let ty = (tile.tile_rect.y - oy) * scale;
            let tw = tile.tile_rect.w * scale;
            let th = tile.tile_rect.h * scale;
            let is_sel = tile.index == selected;
            // Like Dock icons, idle windows sit directly on the glass without a box.
            if is_sel {
                quads.push(
                    UiQuad::solid([tx, ty], [tw, th], contrast.tile_hover, 12.0 * scale)
                        .with_border(tile.selection_ring_px * scale, accent),
                );
            } else if hovered == Some(tile.index) {
                quads.push(UiQuad::solid(
                    [tx, ty],
                    [tw, th],
                    contrast.tile_fill,
                    12.0 * scale,
                ));
            }

            let Some(item) = self.switcher.items().get(tile.index) else {
                continue;
            };
            let icon_tex = hash_str_u64(&item.app_id);
            if !sw.ui.has_texture(icon_tex) {
                let icon = self.icon_cache.get(&item.app_id).unwrap_or_else(|| {
                    let icon = icons::extract_app_icon_64(&item.exe_path, Some(item.hwnd))
                        .unwrap_or_else(|| icons::generate_fallback_icon(64, accent_bgra));
                    self.icon_cache.insert(item.app_id.clone(), icon.clone());
                    icon
                });
                sw.ui
                    .upload_texture_bgra(gpu, icon_tex, icon.width, icon.height, &icon.pixels);
            }
            let icon_quad = |x: f32, y: f32, size: f32| {
                UiDrawBatch::textured(
                    icon_tex,
                    vec![UiQuad::textured(
                        [x, y],
                        [size, size],
                        [0.0, 0.0],
                        [1.0, 1.0],
                        0.0,
                    )],
                )
            };

            if tile.minimized {
                let rx = (tile.thumb_rect.x - ox) * scale;
                let ry = (tile.thumb_rect.y - oy) * scale;
                let rw = tile.thumb_rect.w * scale;
                let rh = tile.thumb_rect.h * scale;
                quads.push(UiQuad::solid(
                    [rx, ry],
                    [rw, rh],
                    [0.06, 0.08, 0.12, 0.38],
                    8.0 * scale,
                ));
                let size = (rw.min(rh) * 0.5).min(64.0 * scale);
                content_batches.push(icon_quad(
                    rx + (rw - size) * 0.5,
                    ry + (rh - size) * 0.5,
                    size,
                ));
            }

            // Label row: app icon, then window title (app name when the title is blank).
            let lx = (tile.label_rect.x - ox) * scale;
            let ly = (tile.label_rect.y - oy) * scale;
            let lh = (tile.label_rect.h * scale).max(14.0);
            let icon_sz = lh * 0.78;
            content_batches.push(icon_quad(lx, ly + (lh - icon_sz) * 0.5, icon_sz));
            let text_x = lx + icon_sz + 6.0 * scale;
            let text_w = (tile.label_rect.w * scale - icon_sz - 6.0 * scale).max(16.0);
            let style = TextStyle::new(12.0 * scale)
                .weight(if is_sel {
                    FontWeight::SemiBold
                } else {
                    FontWeight::Medium
                })
                .align(TextAlign::Left)
                .color(fg_text)
                .max_size(text_w, lh)
                .ellipsis(true);
            let label = if item.title.trim().is_empty() {
                &item.app_name
            } else {
                &item.title
            };
            push_rasterized_text(
                gpu,
                &mut sw.ui,
                self.text_rasterizer.as_mut(),
                label,
                &style,
                [text_x, ly, text_w, lh],
                TextAlign::Left,
                &mut content_batches,
            );

            if hovered == Some(tile.index) {
                let c = tile.close_rect;
                let [cx, cy, cw] = [(c.x - ox) * scale, (c.y - oy) * scale, c.w * scale];
                let over_close = sw
                    .cursor_local_logical
                    .is_some_and(|[px, py]| c.contains(px + ox, py + oy));
                quads.push(UiQuad::solid(
                    [cx, cy],
                    [cw, cw],
                    if over_close {
                        [0.95, 0.28, 0.28, 0.94]
                    } else {
                        [1.0, 0.34, 0.34, 0.26]
                    },
                    cw * 0.5,
                ));
                push_sf_icon_centered(
                    gpu,
                    &mut sw.ui,
                    self.icon_rasterizer.as_mut(),
                    SfIconKind::CloseX,
                    (cw * 0.6).round().clamp(10.0, 24.0) as u32,
                    fg_text,
                    [cx, cy, cw, cw],
                    &mut content_batches,
                );
            }
        }

        let mut batches = Vec::with_capacity(content_batches.len() + 1);
        if !quads.is_empty() {
            batches.push(UiDrawBatch::solid(quads));
        }
        batches.extend(content_batches);
        // Fade on the GPU: animated text colors would thrash the rasterizer cache.
        for quad in batches.iter_mut().flat_map(|b| b.quads.iter_mut()) {
            quad.color[3] *= anim;
            quad.border_color[3] *= anim;
        }

        let frame = match sw.surface_host.surface().get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                sw.surface_host
                    .surface()
                    .configure(gpu.device(), &sw.surface_cfg);
                sw.surface_host.commit();
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("neux_dock_switcher_encoder"),
            });
        sw.glass
            .render_extended(gpu, &mut encoder, &view, &glass_params, &extra);
        sw.ui
            .render_batches(gpu, &mut encoder, &view, res_px, &batches);
        gpu.queue().submit(std::iter::once(encoder.finish()));
        gpu.queue().present(frame);
    }

    pub(super) fn render_genie_window(&mut self, gpu: &GpuContext, frames: &[(isize, GenieFrame)]) {
        let Some(gw) = self.genie_window.as_mut() else {
            return;
        };
        let Some((_, first_frame)) = frames.first() else {
            return;
        };
        let frame = match gw.surface_host.surface().get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                gw.surface_host
                    .surface()
                    .configure(gpu.device(), &gw.surface_cfg);
                gw.surface_host.commit();
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("neux_dock_genie_encoder"),
            });
        gw.genie_renderer.render(
            gpu,
            &mut encoder,
            &view,
            first_frame,
            [gw.width_px as f32, gw.height_px as f32],
        );
        gpu.queue().submit(std::iter::once(encoder.finish()));
        gpu.queue().present(frame);
    }
}
