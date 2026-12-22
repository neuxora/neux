use super::*;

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
        let res_px = [sw.width_px as f32, sw.height_px as f32];

        let mut glass_params = themes::build_glass_params(
            &self.config.glass,
            res_px,
            [0.0, 0.0],
            res_px,
            22.0 * scale,
        );
        glass_params.time = elapsed_secs;
        glass_params.opacity = glass_params.opacity.max(0.86);
        let extra = GlassExtendedParams {
            mode: glass_mode::SOLID_MATTE,
            sheen_strength: sheen.max(0.55),
            ..GlassExtendedParams::default()
        };

        let layout = self.switcher.layout().clone();
        let selected = self.switcher.selected_index();
        let ox = layout.panel_rect.x;
        let oy = layout.panel_rect.y;
        let mut quads = Vec::new();
        let mut text_batches = Vec::new();

        for tile in &layout.tiles {
            let tx = (tile.tile_rect.x - ox) * scale;
            let ty = (tile.tile_rect.y - oy) * scale;
            let tw = tile.tile_rect.w * scale;
            let th = tile.tile_rect.h * scale;
            let is_sel = tile.index == selected;
            let border_w = if is_sel {
                tile.selection_ring_px * scale
            } else {
                1.0 * scale
            };
            let border_col = if is_sel {
                accent
            } else {
                [1.0, 1.0, 1.0, 0.16]
            };
            quads.push(
                UiQuad::solid(
                    [tx, ty],
                    [tw, th],
                    if is_sel {
                        [1.0, 1.0, 1.0, 0.14]
                    } else {
                        [1.0, 1.0, 1.0, 0.07]
                    },
                    12.0 * scale,
                )
                .with_border(border_w, border_col),
            );

            if let Some(item) = self.switcher.items().get(tile.index) {
                let lx = (tile.label_rect.x - ox) * scale;
                let ly = (tile.label_rect.y - oy) * scale;
                let lw = (tile.label_rect.w * scale).max(24.0);
                let lh = (tile.label_rect.h * scale).max(14.0);
                let style = TextStyle::new(12.0 * scale)
                    .weight(if is_sel {
                        FontWeight::SemiBold
                    } else {
                        FontWeight::Medium
                    })
                    .align(TextAlign::Center)
                    .color(fg_text)
                    .max_size(lw, lh);
                push_rasterized_text(
                    gpu,
                    &mut sw.ui,
                    self.text_rasterizer.as_mut(),
                    &item.title,
                    &style,
                    [lx, ly, lw, lh],
                    TextAlign::Center,
                    &mut text_batches,
                );
            }
        }

        let mut batches = Vec::with_capacity(text_batches.len() + 1);
        if !quads.is_empty() {
            batches.push(UiDrawBatch::solid(quads));
        }
        batches.extend(text_batches);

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
