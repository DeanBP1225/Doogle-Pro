//! Layout for the native setup wizard. These values are shared with the Win32
//! window so the Welcome page can be checked without a Windows desktop.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn right(self) -> i32 {
        self.x + self.w
    }
}

pub const CLIENT_WIDTH: i32 = 780;

/// Step titles painted in the header. `&` is a literal character.
pub const STEP_LABELS: [&str; 4] = [
    "1  Welcome",
    "2  Import & Options",
    "3  Installing",
    "4  Ready",
];

/// `DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX`.
/// `DT_NOPREFIX` stops Win32 from turning `&` into an accelerator underline.
pub const HEADER_TEXT_FLAGS: u32 = 0x0000 | 0x0020 | 0x0004 | 0x0800;

pub fn back_shown(step: i32) -> bool {
    step == 1
}

/// The native progress control paints an unthemed white bar. The installer
/// draws its own bar on the Installing step, so the Win32 control stays hidden.
pub fn native_progress_shown(_step: i32) -> bool {
    false
}

pub fn back_button() -> Rect {
    Rect { x: 220, y: 790, w: 120, h: 36 }
}

pub fn next_button() -> Rect {
    Rect { x: 356, y: 790, w: 260, h: 36 }
}

pub fn cancel_button() -> Rect {
    Rect { x: 632, y: 790, w: 120, h: 36 }
}

pub fn header_icon_px() -> i32 {
    56
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_step_shows_the_ampersand_and_hides_the_white_bar() {
        assert_eq!(STEP_LABELS[1], "2  Import & Options");
        assert_eq!(HEADER_TEXT_FLAGS & 0x0800, 0x0800, "DT_NOPREFIX");
        assert!(!back_shown(0), "Back is hidden on Welcome");
        assert!(back_shown(1));
        assert!(!native_progress_shown(0));
        assert!(!native_progress_shown(1));
        assert!(!native_progress_shown(2));
        assert_eq!(header_icon_px(), 56);
    }

    #[test]
    fn bottom_buttons_fit_customize_options_with_padding() {
        let back = back_button();
        let next = next_button();
        let cancel = cancel_button();
        assert!(next.w >= 200, "Customize Options... needs at least 200px");
        assert!(next.w >= 180);
        assert!(back.right() + 12 <= next.x);
        assert!(next.right() + 12 <= cancel.x);
        assert!(cancel.right() <= CLIENT_WIDTH - 24);
        assert_eq!(back.y, next.y);
        assert_eq!(next.y, cancel.y);
        assert!(next.h >= 32);
    }
}
