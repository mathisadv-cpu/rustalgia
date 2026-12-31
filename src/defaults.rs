//! Application par défaut : Windows réserve ce choix à l'utilisateur, on ouvre donc sa page de réglage et on suit l'état.
use crate::media::{PHOTO_EXT, VIDEO_EXT};
use windows::{
    Win32::UI::{
        Shell::{ASSOCF_NONE, ASSOCSTR_PROGID, AssocQueryStringW, ShellExecuteW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

const PROGID: &str = "Rustalgia.Media";

/// Formats que Windows n'ouvre pas encore avec Rustalgia.
#[derive(Default, Clone)]
pub struct Status {
    pub photos: Vec<&'static str>,
    pub videos: Vec<&'static str>,
}

fn is_default(ext: &str) -> bool {
    let mut buf = [0u16; 260];
    let mut n = buf.len() as u32;
    let r = unsafe {
        AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_PROGID, &HSTRING::from(format!(".{ext}")), PCWSTR::null(), Some(PWSTR(buf.as_mut_ptr())), &mut n)
    };
    r.is_ok() && String::from_utf16_lossy(&buf).trim_end_matches('\0') == PROGID
}

pub fn status() -> Status {
    let left = |l: &[&'static str]| l.iter().copied().filter(|e| !is_default(e)).collect();
    Status { photos: left(PHOTO_EXT), videos: left(VIDEO_EXT) }
}

/// Page « Applications par défaut » de Windows, ouverte sur Rustalgia.
pub fn open_settings() -> bool {
    let r = unsafe { ShellExecuteW(None, w!("open"), w!("ms-settings:defaultapps?registeredAppUser=Rustalgia"), None, None, SW_SHOWNORMAL) };
    r.0 as isize > 32
}

#[cfg(test)]
mod tests {
    use super::*;
    /// L'installateur doit déclarer à Windows exactement les formats que l'application sait ouvrir.
    #[test]
    fn installer_declares_every_format() {
        let iss = include_str!("../installer/rustalgia.iss");
        let l = iss.lines().find_map(|l| l.strip_prefix("#define Exts \"")).unwrap();
        let mut a: Vec<_> = l.trim_end_matches('"').split_whitespace().collect();
        let mut b: Vec<_> = PHOTO_EXT.iter().chain(VIDEO_EXT).copied().collect();
        a.sort();
        b.sort();
        assert_eq!(a, b);
    }
}
