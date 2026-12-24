    use super::*;
    use super::dock_items::sort_dock_items_by_zone;

    fn mk_item(id: &str, kind: DockItemKind) -> DockItemInput {
        DockItemInput {
            id: id.to_string(),
            label: id.to_string(),
            kind,
            base_main_span: 44.0,
            magnifiable: true,
        }
    }

    fn mk_app(id: &str) -> DockItemInput {
        mk_item(
            id,
            DockItemKind::App {
                app_id: id.trim_start_matches("app:").to_string(),
                pinned: false,
                running: true,
                focused: false,
                window_count: 1,
            },
        )
    }

    #[test]
    fn new_apps_stay_in_center_zone_when_item_order_is_customized() {
        let mut items = vec![
            mk_item("sys:launchpad", DockItemKind::Launchpad),
            mk_item("sys:spotlight", DockItemKind::Spotlight),
            mk_app("app:chrome"),
            mk_app("app:vscode"),
            mk_app("app:notepad"), // newly opened, not in item_order
            mk_item("widget:media", DockItemKind::MediaPill),
            mk_item("sys:control_center", DockItemKind::ControlCenter),
            mk_item("sys:clock", DockItemKind::Clock),
        ];

        // Custom order: swapped Spotlight/Launchpad, swapped vscode/chrome, swapped clock/media
        let saved_order: Vec<String> = vec![
            "sys:spotlight",
            "sys:launchpad",
            "app:vscode",
            "app:chrome",
            "sys:clock",
            "widget:media",
            "sys:control_center",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        sort_dock_items_by_zone(&mut items, &saved_order);
        let ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "sys:spotlight",
                "sys:launchpad",
                "app:vscode",
                "app:chrome",
                "app:notepad",
                "sys:clock",
                "widget:media",
                "sys:control_center",
            ]
        );
    }

    #[test]
    fn legacy_mixed_item_order_is_normalized_into_three_zones() {
        let mut items = vec![
            mk_item("sys:launchpad", DockItemKind::Launchpad),
            mk_app("app:chrome"),
            mk_item("widget:media", DockItemKind::MediaPill),
            mk_item("sys:clock", DockItemKind::Clock),
        ];
        // Legacy order had widget before app and clock before launchpad
        let legacy: Vec<String> = vec!["sys:clock", "widget:media", "app:chrome", "sys:launchpad"]
            .into_iter()
            .map(String::from)
            .collect();

        sort_dock_items_by_zone(&mut items, &legacy);
        let ids: Vec<&str> = items.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["sys:launchpad", "app:chrome", "sys:clock", "widget:media"]
        );
    }

    #[test]
    fn hidden_dock_waits_for_a_rest_on_its_own_edge() {
        use super::frame::{dwell_reveals, on_reveal_edge};
        let b = ScreenRect::new(0, 0, 2560, 1440);
        let tray = RectF::new(728.0, 1080.0, 592.0, 60.0);
        let at = |x, y| on_reveal_edge((x, y), DockEdge::Bottom, &b, tray, 1.25);
        assert!(at(1280, 1439));
        assert!(!at(1280, 1430), "above the edge");
        assert!(!at(60, 1439), "the corner belongs to the window there");

        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let (up, down) = ((false, false), (true, true));

        let mut d = None;
        assert!(!dwell_reveals(&mut d, true, up, ms(0)));
        assert!(dwell_reveals(&mut d, true, up, ms(300)));

        // A click on the edge is for the window behind, until the cursor leaves.
        let mut d = None;
        dwell_reveals(&mut d, true, up, ms(0));
        dwell_reveals(&mut d, true, down, ms(100));
        assert!(!dwell_reveals(&mut d, true, up, ms(900)));
        dwell_reveals(&mut d, false, up, ms(1000));
        dwell_reveals(&mut d, true, up, ms(1100));
        assert!(dwell_reveals(&mut d, true, up, ms(1400)));

        // A file dragged to the edge still brings the Dock out.
        let mut d = None;
        dwell_reveals(&mut d, true, down, ms(0));
        assert!(dwell_reveals(&mut d, true, down, ms(300)));
    }
