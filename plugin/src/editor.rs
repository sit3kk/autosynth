//! All view and document work runs on the host's main thread.
use super::{COUNT, Document, HostNotifier, MACROS, NAMES, Notice, PluginError, SOURCE, bank};
use plugframe::{Editor, EditorContext, OpenEditor, ParentWindow, ResizeLimits};
use std::cell::Cell;
use std::ffi::{CString, c_char, c_void};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
pub struct Panel {
    pub document: Arc<Document>,
    pub notifier: HostNotifier,
}

struct Session {
    panel: Panel,
    host: EditorContext,
    gesture: Cell<Option<usize>>,
}

impl Session {
    fn selection(&self) -> usize {
        self.panel
            .document
            .select(self.host.plain(0usize), self.host.plain(SOURCE))
    }

    // A project restore can replace the JSON even while a factory sound
    // stays selected. Both parts must match before we accept an edit.
    fn key(&self) -> String {
        format!(
            "{}:{}",
            self.selection(),
            self.panel.document.select(0., 1.)
        )
    }

    fn finish(&self) {
        if let Some(i) = self.gesture.take() {
            self.host.end(i);
        }
    }

    fn edit(&self, index: usize, value: f64) {
        if self.host.plain(index) != value {
            if self.gesture.get() == Some(index) {
                self.host.set_plain(index, value);
                return;
            }
            self.host.begin(index);
            self.host.set_plain(index, value);
            self.host.end(index);
        }
    }

    fn request(&self, message: &str) -> Result<String, PluginError> {
        let doc = &self.panel.document;
        let (op, arg) = message.split_once(' ').unwrap_or((message, ""));
        let arg = if matches!(op, "read" | "begin" | "set" | "apply") {
            let (key, rest) = arg.split_once(' ').unwrap_or((arg, ""));
            if key != self.key() {
                self.finish();
                return Err("The host changed sound. Revert before editing.".into());
            }
            rest
        } else {
            arg
        };
        match op {
            "programs" => return Ok(NAMES.join("\n")),
            "modules" => {
                let specs = autosynth::Registry::standard()
                    .all()
                    .iter()
                    .map(|m| m.describe().to_string())
                    .collect::<Vec<_>>();
                return Ok(format!("[{}]", specs.join(",")));
            }
            "state" => {
                let mut s = self.key();
                for i in 1..=MACROS + 1 {
                    s.push_str(&format!(" {}", self.host.plain(i)));
                }
                return Ok(s);
            }
            "read" => {
                let index = self.selection();
                if index < COUNT {
                    return Ok(bank::preset(index).json.into());
                }
                return Ok(String::from_utf8(doc.bytes())?);
            }
            "begin" => {
                let i = arg.parse::<usize>()?;
                if !(1..=MACROS + 1).contains(&i) {
                    return Err("Invalid control".into());
                }
                self.finish();
                self.gesture.set(Some(i));
                self.host.begin(i);
                return Ok(String::new());
            }
            "end" => {
                self.finish();
                return Ok(String::new());
            }
            "choose" => {
                self.finish();
                if arg == "custom" {
                    if doc.select(0., 1.) == 0 {
                        return Err("No JSON loaded".into());
                    }
                    self.edit(SOURCE, 1.);
                } else {
                    let i = arg.parse::<usize>()?;
                    if i >= COUNT {
                        return Err("Unknown program".into());
                    }
                    self.edit(0, i as f64);
                    self.edit(SOURCE, 0.);
                }
                for knob in 1..=MACROS {
                    self.edit(knob, 0.);
                }
            }
            "set" => {
                let (i, x) = arg.split_once(' ').ok_or("Missing value")?;
                let i = i.parse::<usize>()?;
                let x = x.parse::<f64>()?;
                let min = if i == MACROS + 1 { 0. } else { -1. };
                if !(1..=MACROS + 1).contains(&i) || !(min..=1.).contains(&x) {
                    return Err("Invalid control".into());
                }
                self.edit(i, x);
            }
            "apply" => {
                self.finish();
                let text = arg;
                doc.check(text.as_bytes())?;
                doc.replace(text.as_bytes());
                self.edit(SOURCE, 1.);
                self.panel.notifier.notify(Notice::State);
            }
            _ => return Err("Unknown editor action".into()),
        }
        if op != "set" {
            self.panel.notifier.notify(Notice::ParameterNames);
        }
        Ok(String::new())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.finish();
    }
}

fn page() -> Result<String, PluginError> {
    // Use the web editor's own styles, module editor and rack markup.
    let site = include_str!("../../web/page/index.html");
    let rack = site
        .split_once("<details id=\"studio\">")
        .ok_or("Missing module editor")?
        .1
        .split_once("</details>")
        .ok_or("Missing module controls")?
        .0;
    Ok(include_str!("../editor/index.html")
        .replace("<!-- icon -->", include_str!("../../web/page/icon.svg"))
        .replace("<!-- rack -->", rack)
        .replace("/* styles */", include_str!("../../web/page/style.css"))
        .replace("/* builder */", include_str!("../../web/page/builder.js"))
        .replace("/* controls */", include_str!("../editor/controls.js")))
}

unsafe extern "C" {
    fn as_open(
        parent: *mut c_void,
        html: *const c_char,
        session: *const c_void,
        call: unsafe extern "C" fn(*const c_void, *const u8, usize) -> *mut c_char,
        dispose: unsafe extern "C" fn(*mut c_char),
    ) -> *mut c_void;
    fn as_size(view: *mut c_void, w: f64, h: f64);
    fn as_hide(view: *mut c_void, hidden: bool);
    fn as_close(view: *mut c_void);
}

unsafe extern "C" fn request(session: *const c_void, data: *const u8, len: usize) -> *mut c_char {
    std::panic::catch_unwind(|| {
        // SAFETY: mac.m calls synchronously on the main thread with its
        // live NSData and the Rc held until as_close clears the callback.
        // Keep a second owner over any reentrant host calls.
        let (session, bytes) = unsafe {
            let session = session.cast::<Session>();
            Rc::increment_strong_count(session);
            (Rc::from_raw(session), std::slice::from_raw_parts(data, len))
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            return std::ptr::null_mut();
        };
        let result = session.request(text).unwrap_or_else(|e| format!("!{e}"));
        CString::new(result).map_or(std::ptr::null_mut(), CString::into_raw)
    })
    .unwrap_or(std::ptr::null_mut())
}

unsafe extern "C" fn dispose(ptr: *mut c_char) {
    // SAFETY: mac.m returns each non-null response exactly once, unchanged.
    drop(unsafe { CString::from_raw(ptr) });
}

struct View {
    web: *mut c_void,
    session: *const Session,
}

impl Editor for Panel {
    fn size(&self) -> (f64, f64) {
        (840., 620.)
    }
    fn resize_limits(&self) -> Option<ResizeLimits> {
        ResizeLimits::new((540., 400.), (1800., 1300.))
    }
    fn open(
        &mut self,
        parent: ParentWindow,
        _: Option<f64>,
        host: EditorContext,
    ) -> Result<Box<dyn OpenEditor>, PluginError> {
        let session = Rc::new(Session {
            panel: self.clone(),
            gesture: Cell::default(),
            host,
        });
        let html = CString::new(page()?)?;
        let session = Rc::into_raw(session);
        // SAFETY: plugframe supplies the parent NSView for this editor's
        // lifetime. WebKit copies the HTML. View owns the callback data.
        let web = unsafe {
            as_open(
                parent.handle().as_ptr(),
                html.as_ptr(),
                session.cast(),
                request,
                dispose,
            )
        };
        if web.is_null() {
            // SAFETY: opening failed, so no callback holds this reference.
            drop(unsafe { Rc::from_raw(session) });
            return Err("Could not open WebKit on the main thread".into());
        }
        Ok(Box::new(View { web, session }))
    }
}

impl OpenEditor for View {
    fn set_size(&self, w: f64, h: f64) -> Result<(), PluginError> {
        if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
            return Err("Invalid size".into());
        }
        // SAFETY: all view methods use the retained view on the main thread.
        unsafe { as_size(self.web, w, h) };
        Ok(())
    }
    fn set_scale(&self, _: f64) -> Result<(), PluginError> {
        Ok(())
    }
    fn show(&self) -> Result<(), PluginError> {
        // SAFETY: the retained view is live until Drop.
        unsafe { as_hide(self.web, false) };
        Ok(())
    }
    fn hide(&self) -> Result<(), PluginError> {
        // SAFETY: the retained view is live until Drop.
        unsafe { as_hide(self.web, true) };
        Ok(())
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: close once, before releasing the callback's Rc.
        unsafe {
            as_close(self.web);
            drop(Rc::from_raw(self.session));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AutoSynth;
    use plugframe::{StateKind, testing::TestHost};

    fn session(h: &TestHost<AutoSynth>) -> Session {
        Session {
            host: h.editor_context(),
            gesture: Cell::default(),
            panel: Panel {
                document: h.plugin().document.clone(),
                notifier: h.plugin().notifier.get().unwrap().clone(),
            },
        }
    }

    #[test]
    fn editor_embeds_the_shared_rack_and_catalog() {
        let html = page().unwrap();
        for part in [
            "export function builder(",
            "id=\"nodes\"",
            "id=\"parameters\"",
            "messageHandlers.synth",
        ] {
            assert!(html.contains(part), "{part}");
        }
        let host = TestHost::<AutoSynth>::new();
        let s = session(&host);
        assert!(s.request("modules").unwrap().contains("\"type\":\"osc\""));
        assert_eq!(s.request("programs").unwrap().lines().count(), COUNT);
    }

    #[test]
    fn editor_preserves_host_output_and_rejects_bad_controls() {
        let h = TestHost::<AutoSynth>::new();
        let s = session(&h);
        s.request("set 0:0 1 -0.5").unwrap();
        s.request("set 0:0 7 0.25").unwrap();
        assert_eq!(h.parameters().plain(1usize), -0.5);
        let before = h.save(StateKind::Project);
        for bad in [
            "set 0:0 0 0",
            "set 0:0 1 NaN",
            "set 0:0 7 -0.1",
            "set 0:0 8 1",
            "choose 115",
            "choose custom",
        ] {
            assert!(s.request(bad).is_err(), "{bad}");
            assert_eq!(h.save(StateKind::Project), before);
        }
        s.request("choose 2").unwrap();
        assert_eq!(s.request("state").unwrap(), "2:0 0 0 0 0 0 0 0.25");
    }

    #[test]
    fn one_gesture_per_drag_even_if_the_view_closes() {
        use plugframe::testing::{HostEdit::*, RecordingHost};
        let recorder = Rc::new(RecordingHost::default());
        let h = TestHost::<AutoSynth>::new().with_host(recorder.clone());
        let s = session(&h);
        s.request("begin 0:0 7").unwrap();
        s.request("set 0:0 7 0.25").unwrap();
        s.request("set 0:0 7 0.5").unwrap();
        s.request("end").unwrap();
        assert_eq!(
            recorder.take(),
            [Begin(7), Perform(7, 0.25), Perform(7, 0.5), End(7)]
        );
        s.request("begin 0:0 1").unwrap();
        drop(s);
        assert_eq!(recorder.take(), [Begin(1), End(1)]);
    }

    #[test]
    fn a_stale_or_invalid_draft_cannot_overwrite_the_project() {
        let h = TestHost::<AutoSynth>::new();
        let s = session(&h);
        let text = s.request("read 0:0").unwrap();
        assert!(h.apply_preset(2));
        assert!(s.request("read 0:0").is_err());
        assert!(s.request(&format!("apply 0:0 {text}")).is_err());
        s.request(&format!("apply 2:0 {text}")).unwrap();
        let id = s.key();
        assert!(s.selection() > COUNT);
        let before = h.save(StateKind::Project);
        assert!(s.request(&format!("apply {id} {{}}")).is_err());
        assert!(
            s.request(&format!(
                "apply {id} {}",
                " ".repeat(super::super::document::LIMIT + 1)
            ))
            .is_err()
        );
        assert_eq!(h.save(StateKind::Project), before);
        s.request("choose 1").unwrap();
        let old = s.key();
        h.plugin().document.replace(bank::preset(2).json.as_bytes());
        assert!(s.request(&format!("apply {old} {text}")).is_err());
        assert!(s.request(&format!("set {old} 1 0.4")).is_err());
        assert_eq!(h.parameters().plain(1usize), 0.);
        h.plugin().document.replace(text.as_bytes());
        s.request("choose custom").unwrap();
        let id = s.key();
        assert_eq!(s.request(&format!("read {id}")).unwrap(), text);
        let b = TestHost::<AutoSynth>::new();
        b.restore(&before, StateKind::Project).unwrap();
        let other = session(&b);
        assert_eq!(
            other.request(&format!("read {}", other.key())).unwrap(),
            text
        );
    }
}
