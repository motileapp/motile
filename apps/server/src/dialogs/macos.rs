//! The Mac's dialogs: the windows of the system's agents that show them, found in the window list,
//! and what one says, read off a picture of it with Vision.

use motile_protocol::wire::{Area, DialogKind};
use objc2::AnyThread;
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect};
use objc2_core_graphics::{
    CGDisplayBounds, CGMainDisplayID, CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo,
    CGWindowListOption, kCGNullWindowID, kCGWindowBounds, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerName,
};
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel};

use super::Window;
use crate::spawn::Start;

/// The processes that show the system's dialogs, and what each shows.
const OWNERS: [(&str, DialogKind); 5] = [
    ("SecurityAgent", DialogKind::Password),
    ("coreautha", DialogKind::TouchId),
    ("universalAccessAuthWarn", DialogKind::Permission),
    ("UserNotificationCenter", DialogKind::Alert),
    ("CoreServicesUIAgent", DialogKind::Alert),
];
/// Smaller than this, in points, a window of theirs is no dialog.
const SMALLEST: f64 = 80.0;

pub fn windows() -> Vec<Window> {
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, kCGNullWindowID) else {
        return Vec::new();
    };
    let list: CFRetained<CFArray<CFDictionary<CFString, CFType>>> = unsafe { CFRetained::cast_unchecked(list) };
    let screen = CGDisplayBounds(CGMainDisplayID());
    list.iter().filter_map(|info| window(&info, screen)).collect()
}

fn window(info: &CFDictionary<CFString, CFType>, screen: CGRect) -> Option<Window> {
    let owner = info.get(unsafe { kCGWindowOwnerName })?.downcast::<CFString>().ok()?.to_string();
    let kind = OWNERS.iter().find(|(name, _)| *name == owner)?.1;
    let number = |key: &CFString| info.get(key)?.downcast::<CFNumber>().ok()?.as_cgfloat();
    if number(unsafe { kCGWindowLayer })? <= 0.0 {
        return None;
    }
    let id = number(unsafe { kCGWindowNumber })? as u32;
    let bounds = info.get(unsafe { kCGWindowBounds })?.downcast::<CFDictionary>().ok()?;
    let mut rect = CGRect::default();
    if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut rect) } {
        return None;
    }
    if rect.size.width < SMALLEST || rect.size.height < SMALLEST || screen.size.width <= 0.0 {
        return None;
    }
    let area = Area {
        x: (rect.origin.x - screen.origin.x) / screen.size.width,
        y: (rect.origin.y - screen.origin.y) / screen.size.height,
        width: rect.size.width / screen.size.width,
        height: rect.size.height / screen.size.height,
    };
    Some(Window { id, kind, area })
}

/// The window's lines of text, top to bottom. Needs the screen recording permission the screen
/// already does.
pub fn text(window: u32) -> Option<Vec<String>> {
    let file = std::env::temp_dir().join(format!("motile-dialog-{}.png", uuid::Uuid::new_v4()));
    let path = file.to_str()?.to_string();
    let taken = std::process::Command::new("/usr/sbin/screencapture")
        .args(["-x", "-o", &format!("-l{window}"), &path])
        .run_status()
        .is_ok_and(|status| status.success());
    let lines = taken.then(|| read(&path)).flatten();
    let _ = std::fs::remove_file(&file);
    lines
}

/// Reads a corner of the screen once, as the first reading loads Vision's model, which can take
/// a minute and would hold up telling of the first dialog.
pub fn warm_up() {
    let file = std::env::temp_dir().join(format!("motile-warm-up-{}.png", uuid::Uuid::new_v4()));
    let Some(path) = file.to_str() else { return };
    let taken = std::process::Command::new("/usr/sbin/screencapture")
        .args(["-x", "-R0,0,240,30", path])
        .run_status()
        .is_ok_and(|status| status.success());
    if taken {
        read(path);
    }
    let _ = std::fs::remove_file(&file);
}

fn read(path: &str) -> Option<Vec<String>> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let options = NSDictionary::new();
    let handler = unsafe { VNImageRequestHandler::initWithURL_options(VNImageRequestHandler::alloc(), &url, &options) };
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    let requests: objc2::rc::Retained<NSArray<VNRequest>> = NSArray::from_slice(&[request.as_ref()]);
    handler.performRequests_error(&requests).ok()?;
    let results = request.results()?;
    let lines =
        results.iter().filter_map(|observation| Some(observation.topCandidates(1).firstObject()?.string().to_string()));
    Some(lines.collect())
}
