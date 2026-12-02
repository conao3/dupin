use std::collections::BTreeMap;
use std::fs::File;
use std::path::PathBuf;

use memmap2::Mmap;
use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType, CFURL, CFURLPathStyle};
use objc2_core_text::{
    CTFont, CTFontCollection, CTFontDescriptor, CTFontUIFontType, kCTFontFamilyNameAttribute,
    kCTFontURLAttribute,
};

pub fn system_ui_font() -> Option<&'static [u8]> {
    let file = File::open(system_ui_font_path()?).ok()?;
    // SAFETY: A system font file under /System, which is read-only and never truncated while
    // mapped. The map is leaked, so the slice lives as long as the process.
    let map = unsafe { Mmap::map(&file) }.ok()?;
    Some(Box::leak(Box::new(map)))
}

pub fn installed_families() -> Vec<String> {
    // SAFETY: Matching the available fonts' descriptors only reads the font database.
    let Some(descriptors) =
        (unsafe { CTFontCollection::from_available_fonts(None).matching_font_descriptors() })
    else {
        return Vec::new();
    };
    // SAFETY: The matching descriptors are CTFontDescriptors; CFArray's element type is a
    // marker only, so retyping it reads the same elements.
    let descriptors: &CFArray<CFType> =
        unsafe { &*(&*descriptors as *const CFArray).cast::<CFArray<CFType>>() };
    let mut families: BTreeMap<String, String> = BTreeMap::new();
    for descriptor in descriptors.iter() {
        let Ok(descriptor) = descriptor.downcast::<CTFontDescriptor>() else {
            continue;
        };
        // SAFETY: `kCTFontFamilyNameAttribute` is CoreText's constant key for the family name.
        let Some(name) = (unsafe { descriptor.attribute(kCTFontFamilyNameAttribute) }) else {
            continue;
        };
        let Ok(name) = name.downcast::<CFString>() else {
            continue;
        };
        let name = name.to_string();
        if !name.starts_with('.') {
            families.entry(name.to_lowercase()).or_insert(name);
        }
    }
    families.into_values().collect()
}

fn system_ui_font_path() -> Option<PathBuf> {
    // SAFETY: A CoreText font made for its URL attribute only; `kCTFontURLAttribute` is
    // CoreText's constant key.
    let url = unsafe {
        let font = CTFont::new_ui_font_for_language(CTFontUIFontType::System, 0.0, None)?;
        font.attribute(kCTFontURLAttribute)?
    };
    let url: CFRetained<CFURL> = url.downcast().ok()?;
    let path = url.file_system_path(CFURLPathStyle::CFURLPOSIXPathStyle)?;
    Some(PathBuf::from(path.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_the_system_ui_font() {
        let font = system_ui_font().expect("CoreText names the system UI font's file");
        assert!(font.starts_with(&[0, 1, 0, 0]) || font.starts_with(b"ttcf"));
    }

    #[test]
    fn lists_installed_families() {
        let families = installed_families();
        assert!(families.iter().any(|f| f == "Menlo"), "Menlo ships with macOS");
        assert!(!families.iter().any(|f| f.starts_with('.')));
    }
}
