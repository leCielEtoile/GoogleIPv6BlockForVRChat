use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

pub enum TrayAction {
    Show,
    Quit,
}

pub struct TrayHandle {
    _icon: TrayIcon,
    show_item_id: tray_icon::menu::MenuId,
    quit_item_id: tray_icon::menu::MenuId,
}

impl TrayHandle {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let show_item = MenuItem::new("表示", true, None);
        let quit_item = MenuItem::new("終了", true, None);
        let show_item_id = show_item.id().clone();
        let quit_item_id = quit_item.id().clone();

        let menu = Menu::new();
        menu.append(&show_item)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&quit_item)?;

        let icon = make_icon();

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Google IPv6 Block Tool for VRChat")
            .with_icon(icon)
            .build()?;

        Ok(Self {
            _icon: tray,
            show_item_id,
            quit_item_id,
        })
    }

    pub fn update_tooltip(&self, is_blocking: bool) {
        let text = if is_blocking {
            "Google IPv6 Block Tool - 有効"
        } else {
            "Google IPv6 Block Tool - 無効"
        };
        self._icon.set_tooltip(Some(text)).ok();
    }

    // eframe::App::update() の先頭で毎フレーム呼ぶ
    pub fn poll(&self) -> Option<TrayAction> {
        // ダブルクリックで表示
        if let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                return Some(TrayAction::Show);
            }
        }

        // メニュー操作
        if let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.show_item_id {
                return Some(TrayAction::Show);
            }
            if event.id == self.quit_item_id {
                return Some(TrayAction::Quit);
            }
        }

        None
    }
}

fn make_icon() -> Icon {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    // シールド型の簡易アイコン（緑系）
    for y in 0..SIZE {
        for x in 0..SIZE {
            let cx = SIZE / 2;
            let top = 4usize;
            let half_w = 12usize;

            // シールド形状の判定
            let in_shield = if y < top + 16 {
                let dist = if x >= cx { x - cx } else { cx - x };
                dist <= half_w
            } else {
                // 下部は三角形に絞る
                let shrink = (y - (top + 16)) * half_w / (SIZE - top - 16).max(1);
                let dist = if x >= cx { x - cx } else { cx - x };
                dist + shrink <= half_w
            };

            let idx = (y * SIZE + x) * 4;
            if in_shield {
                rgba[idx] = 40;
                rgba[idx + 1] = 167;
                rgba[idx + 2] = 69;
                rgba[idx + 3] = 255;
            } else {
                rgba[idx + 3] = 0; // 透明
            }
        }
    }

    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32).expect("アイコン生成失敗")
}
