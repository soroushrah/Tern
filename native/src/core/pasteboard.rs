//! Files on the Mac's clipboard (what Finder copies and pastes): Tern writes the files you copy in its tree, and reads the
//! files you copied in Finder. Tests use a clipboard of their own (by name), never yours.
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::ClassType;
use objc2_app_kit::{NSPasteboard, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSString, NSURL};

fn board(name: Option<&str>) -> Retained<NSPasteboard> {
    // tests: a clipboard of their own (never yours)
    let env = std::env::var("TERN_PASTEBOARD").ok();
    let name = name.or(env.as_deref());
    match name { Some(n) => NSPasteboard::pasteboardWithName(&NSString::from_str(n)), None => NSPasteboard::generalPasteboard() }
}
/// How many times the clipboard changed (to know whether what is there is still what Tern put).
pub fn change_count(name: Option<&str>) -> isize { board(name).changeCount() }
/// Put these files on the clipboard (Finder can paste them); the clipboard's count afterwards.
pub fn write_files(paths: &[String], name: Option<&str>) -> isize {
    let pb = board(name);
    pb.clearContents();
    let urls: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = paths.iter().map(|p| ProtocolObject::from_retained(NSURL::fileURLWithPath(&NSString::from_str(p)))).collect();
    pb.writeObjects(&NSArray::from_retained_slice(&urls));
    pb.changeCount()
}
/// The files on the clipboard (copied in Finder or here); none when it holds something else.
pub fn read_files(name: Option<&str>) -> Vec<String> {
    let pb = board(name);
    let classes = NSArray::from_slice(&[NSURL::class() as &objc2::runtime::AnyClass]);
    let Some(objs) = (unsafe { pb.readObjectsForClasses_options(&classes, None) }) else { return vec![] };
    objs.iter().filter_map(|o: Retained<AnyObject>| o.downcast::<NSURL>().ok()).filter(|u| u.isFileURL()).filter_map(|u| u.path().map(|p| p.to_string())).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn files_go_on_the_clipboard_and_come_back() {
        let name = format!("tern-test-{}", std::process::id());
        let d = std::env::temp_dir().join(format!("tern-pb-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("a file.txt"), d.join("b.png")); std::fs::write(&a, "a").unwrap(); std::fs::write(&b, "b").unwrap();
        let paths = vec![a.to_string_lossy().to_string(), b.to_string_lossy().to_string()];
        let n = super::write_files(&paths, Some(&name));
        assert_eq!(super::change_count(Some(&name)), n);
        let back: Vec<String> = super::read_files(Some(&name)).into_iter().map(|p| std::fs::canonicalize(p).unwrap().to_string_lossy().to_string()).collect();
        let want: Vec<String> = paths.iter().map(|p| std::fs::canonicalize(p).unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(back, want, "the same files, in order (spaces kept)");
        let _ = std::fs::remove_dir_all(&d);
    }
}
