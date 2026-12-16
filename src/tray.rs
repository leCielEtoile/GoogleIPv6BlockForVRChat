use crate::state::Blocking;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

pub enum TrayAction {
    Show,
    Quit,
}

pub struct TrayHandle {
    icon: TrayIcon,
}

impl TrayHandle {
    /// トレイ操作は `action_tx` へ通知する。ウィンドウが非表示で描画が止まっていても届く。
    pub fn new(action_tx: UnboundedSender<TrayAction>) -> Result<Self, Box<dyn std::error::Error>> {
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

        let menu_tx = action_tx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if event.id == show_item_id {
                menu_tx.send(TrayAction::Show).ok();
            } else if event.id == quit_item_id {
                menu_tx.send(TrayAction::Quit).ok();
            }
        })));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                action_tx.send(TrayAction::Show).ok();
            }
        }));

        Ok(Self { icon: tray })
    }

    pub fn update_tooltip(&self, blocking: Blocking) {
        let text = match blocking {
            Blocking::On => "Google IPv6 Block Tool - 有効",
            Blocking::Off => "Google IPv6 Block Tool - 無効",
        };
        self.icon.set_tooltip(Some(text)).ok();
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
                let dist = x.abs_diff(cx);
                dist <= half_w
            } else {
                // 下部は三角形に絞る
                let shrink = (y - (top + 16)) * half_w / (SIZE - top - 16).max(1);
                let dist = x.abs_diff(cx);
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

    #[expect(clippy::cast_possible_truncation, reason = "SIZE は 32")]
    let size = SIZE as u32;
    Icon::from_rgba(rgba, size, size).expect("アイコン生成失敗")
}
