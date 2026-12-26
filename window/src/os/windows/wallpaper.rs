use crate::wallpaper::{Wallpaper, WallpaperFit};
use crate::ScreenRect;
use std::path::PathBuf;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    DesktopWallpaper, IDesktopWallpaper, DWPOS_CENTER, DWPOS_FIT, DWPOS_SPAN, DWPOS_STRETCH,
    DWPOS_TILE,
};

/// On a thread that has nothing else to do with COM
pub(crate) fn wallpapers() -> anyhow::Result<Vec<Wallpaper>> {
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED)?;
        let found = ask();
        CoUninitialize();
        found
    }
}

unsafe fn ask() -> anyhow::Result<Vec<Wallpaper>> {
    let desktop: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
    #[allow(non_upper_case_globals)]
    let fit = match desktop.GetPosition()? {
        DWPOS_CENTER => WallpaperFit::Center,
        DWPOS_TILE => WallpaperFit::Tile,
        DWPOS_STRETCH => WallpaperFit::Stretch,
        DWPOS_FIT => WallpaperFit::Fit,
        DWPOS_SPAN => WallpaperFit::Span,
        _ => WallpaperFit::Fill,
    };
    let [red, green, blue, _] = desktop.GetBackgroundColor()?.to_le_bytes();
    // Windows' own copy, always in a format that is easy to read
    let copy = std::env::var_os("APPDATA")
        .map(|dir| PathBuf::from(dir).join("Microsoft/Windows/Themes/TranscodedWallpaper"));

    let mut found = vec![];
    for idx in 0..desktop.GetMonitorDevicePathCount()? {
        let id = desktop.GetMonitorDevicePathAt(idx)?;
        // Fails for a screen that was there once
        let rect = desktop.GetMonitorRECT(PCWSTR(id.0));
        let picture = desktop
            .GetWallpaper(PCWSTR(id.0))
            .map(|path| take_string(path));
        CoTaskMemFree(id.0 as _);
        let Ok(rect) = rect else { continue };
        if rect.right <= rect.left || rect.bottom <= rect.top {
            continue;
        }
        let pictures = match picture {
            Ok(path) if !path.is_empty() => std::iter::once(PathBuf::from(path))
                .chain(copy.clone())
                .collect(),
            _ => vec![],
        };
        found.push(Wallpaper {
            screen: ScreenRect::new(
                euclid::point2(rect.left as isize, rect.top as isize),
                euclid::size2(
                    (rect.right - rect.left) as isize,
                    (rect.bottom - rect.top) as isize,
                ),
            ),
            pictures: pictures
                .into_iter()
                .map(|path| {
                    let written = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                    (path, written)
                })
                .collect(),
            fit,
            color: [red, green, blue],
        });
    }
    Ok(found)
}

unsafe fn take_string(text: PWSTR) -> String {
    let mut len = 0;
    while *text.0.add(len) != 0 {
        len += 1;
    }
    let string = String::from_utf16_lossy(std::slice::from_raw_parts(text.0, len));
    CoTaskMemFree(text.0 as _);
    string
}
