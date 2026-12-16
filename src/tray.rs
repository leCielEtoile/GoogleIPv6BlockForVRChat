use crate::state::Blocking;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
use windows::Win32::{
    Foundation::HWND,
    UI::Shell::{Shell_NotifyIconW, NIF_INFO, NIIF_INFO, NIM_MODIFY, NOTIFYICONDATAW},
};

/// tray-icon が最初のアイコンに割り当てる番号(1 は `TrayIconId` の生成に使われる)。
/// 公開されていない値のため、下のテストで確認する。
const TRAY_ICON_ID: u32 = 2;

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

    /// 画面を閉じていても気付けるよう、Windows の通知を出す。
    pub fn notify(&self, title: &str, text: &str) -> windows::core::Result<()> {
        let mut data = NOTIFYICONDATAW {
            hWnd: HWND(self.icon.window_handle()),
            uID: TRAY_ICON_ID,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "構造体の大きさは u32 に収まる"
        )]
        let size = size_of::<NOTIFYICONDATAW>() as u32;
        data.cbSize = size;
        copy_utf16(&mut data.szInfoTitle, title);
        copy_utf16(&mut data.szInfo, text);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) }.ok()
    }

    pub fn update_tooltip(&self, blocking: Blocking) {
        let text = match blocking {
            Blocking::On => "Google IPv6 Block Tool - 有効",
            Blocking::Off => "Google IPv6 Block Tool - 無効",
        };
        self.icon.set_tooltip(Some(text)).ok();
    }
}

/// 終端の 0 を残して、入る分だけ書き込む。
fn copy_utf16(buffer: &mut [u16], text: &str) {
    let capacity = buffer.len().saturating_sub(1);
    for (slot, unit) in buffer[..capacity].iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// tray-icon の更新でアイコンの番号が変わると失敗する。
    #[test]
    #[ignore = "通知領域にアイコンを作成する"]
    fn notifies_through_the_created_icon() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let tray = TrayHandle::new(tx).unwrap();
        tray.notify("テスト", "通知").unwrap();
    }

    #[test]
    fn truncates_long_text_and_keeps_the_terminator() {
        let mut buffer = [0; 4];
        copy_utf16(&mut buffer, "abcdef");
        assert_eq!(buffer, [0x61, 0x62, 0x63, 0]);
    }
}
