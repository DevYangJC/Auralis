//! Windows UI Automation backend for [`crate::uia`].
//!
//! Adapted from Freefall (MIT License, Copyright (c) 2026 Freefall
//! contributors; see `LICENSE-FREEFALL.txt`):
//! `clients/windows/src/win/ax.rs` and `clients/windows/src/uia.rs`. Auralis
//! reads only the current foreground window's process, omits sensitive
//! property IDs from the cache request, and reads names/automation ids/help
//! text/values only after a node has been proven non-secure and owned by the
//! target process instance.

use crate::uia::{self, ActResult, FallbackKind, Node, Patterns, Plan, RawCapture, Snapshot};
use std::collections::HashMap;
use std::ffi::c_void;
use windows::Win32::Foundation::{
    CloseHandle, FILETIME, HANDLE, HWND, RPC_E_CHANGED_MODE, S_FALSE, S_OK, WAIT_TIMEOUT,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
    IUIAutomationLegacyIAccessiblePattern, IUIAutomationSelectionItemPattern,
    IUIAutomationTogglePattern, IUIAutomationValuePattern, TreeScope_Subtree,
    UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId, UIA_ClassNamePropertyId,
    UIA_ControlTypePropertyId, UIA_ExpandCollapsePatternId, UIA_HasKeyboardFocusPropertyId,
    UIA_HelpTextPropertyId, UIA_InvokePatternId, UIA_IsDialogPropertyId, UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_LegacyIAccessiblePatternId,
    UIA_NamePropertyId, UIA_NativeWindowHandlePropertyId, UIA_PROPERTY_ID,
    UIA_ProcessIdPropertyId, UIA_SelectionItemPatternId, UIA_TogglePatternId, UIA_ValuePatternId,
    UIA_WindowIsModalPropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::BSTR;

const BOUNDING_RECTANGLE: i32 = 30001;
const PROCESS_ID: i32 = 30002;
const CONTROL_TYPE: i32 = 30003;
const HAS_KEYBOARD_FOCUS: i32 = 30008;
const IS_ENABLED: i32 = 30010;
const CLASS_NAME: i32 = 30012;
const IS_PASSWORD: i32 = 30019;
const IS_OFFSCREEN: i32 = 30022;
const WINDOW_IS_MODAL: i32 = 30077;
const IS_DIALOG: i32 = 30174;

/// Deliberately excludes Name, AutomationId, HelpText and Value. Those are
/// fetched individually only after a node is known to be non-secure and in
/// the target process.
const CACHED_PROPERTIES: [i32; 9] = [
    BOUNDING_RECTANGLE,
    PROCESS_ID,
    CONTROL_TYPE,
    HAS_KEYBOARD_FOCUS,
    IS_ENABLED,
    CLASS_NAME,
    IS_PASSWORD,
    IS_OFFSCREEN,
    UIA_NativeWindowHandlePropertyId.0,
];
const OPTIONAL_DIALOG_PROPERTIES: [i32; 2] = [WINDOW_IS_MODAL, IS_DIALOG];

const MAX_NODES: usize = uia::MAX_NODES;
const MAX_DEPTH: usize = uia::MAX_DEPTH;

fn err(what: &'static str) -> impl Fn(windows::core::Error) -> String {
    move |e| format!("uia: {what}: {e}")
}

fn bstr_string(value: &BSTR) -> String {
    value.display().to_string()
}

#[derive(Clone, Copy)]
enum Intent<'a> {
    Click,
    Focus,
    Type(&'a str),
}

struct ComGuard {
    uninitialize: bool,
}

impl ComGuard {
    fn new() -> Result<Self, String> {
        // SAFETY: balanced by Drop when this call initialized the apartment.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self { uninitialize: true })
        } else if hr == RPC_E_CHANGED_MODE {
            // The caller's thread already belongs to a COM apartment. That is
            // enough for UI Automation; this guard must not uninitialize it.
            Ok(Self { uninitialize: false })
        } else {
            Err(format!("uia: CoInitializeEx failed: {hr:?}"))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.uninitialize {
            // SAFETY: paired with the successful CoInitializeEx in new().
            unsafe { CoUninitialize() };
        }
    }
}

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess and is closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn process_start_time(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    // SAFETY: query access plus SYNCHRONIZE; ownership is in ProcessHandle.
    let handle = ProcessHandle(unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }
    .ok()?);
    // SAFETY: a zero-time wait on a handle this function owns.
    if unsafe { WaitForSingleObject(handle.0, 0) } != WAIT_TIMEOUT {
        return None;
    }
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: four valid out-pointers for the duration of the call.
    unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    let ticks = ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64;
    (ticks != 0).then_some(ticks)
}

fn foreground() -> u64 {
    // SAFETY: read-only user32 query.
    unsafe { GetForegroundWindow().0 as u64 }
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: valid out-pointer; an invalid window yields pid 0.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

fn hwnd(raw: u64) -> HWND {
    HWND(raw as usize as *mut c_void)
}

#[derive(Clone)]
struct CachedElement(IUIAutomationElement);

impl CachedElement {
    fn is_offscreen(&self) -> Option<bool> {
        // SAFETY: cached read from this thread's UIA client.
        unsafe { self.0.CachedIsOffscreen() }.ok().map(|b| b.as_bool())
    }

    fn is_secure(&self) -> bool {
        // Unknown security classification fails closed.
        // SAFETY: cached read from this thread's UIA client.
        unsafe { self.0.CachedIsPassword() }
            .map(|b| b.as_bool())
            .unwrap_or(true)
    }

    fn rect(&self) -> [i32; 4] {
        // SAFETY: cached read from this thread's UIA client.
        let r = unsafe { self.0.CachedBoundingRectangle() }.unwrap_or_default();
        [
            r.left,
            r.top,
            (r.right - r.left).max(0),
            (r.bottom - r.top).max(0),
        ]
    }

    fn children(&self, limit: usize) -> Vec<Self> {
        // SAFETY: cached children belong to the same tree/cache request.
        let list = unsafe { self.0.GetCachedChildren() }.ok();
        let n = list
            .as_ref()
            .and_then(|l| unsafe { l.Length() }.ok())
            .unwrap_or(0)
            .max(0) as usize;
        (0..n.min(limit))
            .filter_map(|i| {
                // SAFETY: i is below Length() and the array remains live.
                unsafe { list.as_ref()?.GetElement(i as i32) }
                    .ok()
                    .map(Self)
            })
            .collect()
    }
}

fn cached_bool(element: &IUIAutomationElement, id: i32) -> bool {
    // SAFETY: cached read from this thread's UIA client.
    unsafe { element.GetCachedPropertyValue(UIA_PROPERTY_ID(id)) }
        .ok()
        .and_then(|v| bool::try_from(&v).ok())
        .unwrap_or(false)
}

fn query_patterns(element: &IUIAutomationElement) -> Patterns {
    // SAFETY: pattern queries on a live element of the current foreground
    // process; failures mean that pattern is not offered.
    unsafe {
        Patterns {
            invoke: element
                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .is_ok(),
            toggle: element
                .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                .is_ok(),
            selection_item: element
                .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
                .is_ok(),
            expand_collapse: element
                .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                    UIA_ExpandCollapsePatternId,
                )
                .is_ok(),
            value: element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .is_ok(),
            default_action: element
                .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                    UIA_LegacyIAccessiblePatternId,
                )
                .and_then(|p| p.CurrentDefaultAction())
                .is_ok_and(|a| !a.is_empty()),
        }
    }
}

pub(crate) struct LiveCapture {
    pub(crate) raw: RawCapture,
    live: Vec<IUIAutomationElement>,
    _com: ComGuard,
}

impl LiveCapture {
    fn patterns_for(&self, element: &uia::Element) -> Patterns {
        if element.secure {
            Patterns::default()
        } else {
            self.live
                .get(element.handle)
                .map(query_patterns)
                .unwrap_or_default()
        }
    }
}

struct TreeReader {
    target_pid: u32,
    target_start: u64,
    start_times: HashMap<u32, Option<u64>>,
    store: Vec<IUIAutomationElement>,
    seen: usize,
}

impl TreeReader {
    fn owns(&mut self, element: &IUIAutomationElement) -> bool {
        // SAFETY: cached property read on this UIA client's element.
        let pid = unsafe { element.CachedProcessId() }.unwrap_or(0) as u32;
        pid == self.target_pid
            && *self
                .start_times
                .entry(pid)
                .or_insert_with(|| process_start_time(pid))
                == Some(self.target_start)
    }

    fn read(
        &mut self,
        cached: &CachedElement,
        depth: usize,
    ) -> Option<Node> {
        if depth > MAX_DEPTH || self.seen >= MAX_NODES || !self.owns(&cached.0) {
            return None;
        }
        self.seen += 1;
        let secure = cached.is_secure();
        let rect = cached.rect();
        let offscreen = cached.is_offscreen().unwrap_or(false);
        // SAFETY: cached reads from this UIA client's element.
        let enabled = unsafe { cached.0.CachedIsEnabled() }
            .map(|b| b.as_bool())
            .unwrap_or(false);

        if secure {
            let handle = self.store.len();
            self.store.push(cached.0.clone());
            return Some(Node {
                handle,
                control_type: uia::control::EDIT,
                secure: true,
                enabled,
                rect,
                offscreen,
                ..Default::default()
            });
        }

        // SAFETY: cached reads from this UIA client's element.
        let (control_type, focused, class_name, is_modal, is_dialog) = unsafe {
            (
                cached.0.CachedControlType().map(|c| c.0).unwrap_or(0),
                cached.0
                    .CachedHasKeyboardFocus()
                    .map(|b| b.as_bool())
                    .unwrap_or(false),
                cached
                    .0
                    .CachedClassName()
                    .map(|s| bstr_string(&s))
                    .unwrap_or_default(),
                cached_bool(&cached.0, WINDOW_IS_MODAL),
                cached_bool(&cached.0, IS_DIALOG),
            )
        };

        // Sensitive properties are read only now that both process ownership
        // and the non-secure classification have been established.
        // SAFETY: current reads on a live, non-secure element in the target.
        let (name, automation_id, help_text) = unsafe {
            (
                cached.0.CurrentName().map(|s| bstr_string(&s)).unwrap_or_default(),
                cached
                    .0
                    .CurrentAutomationId()
                    .map(|s| bstr_string(&s))
                    .unwrap_or_default(),
                cached
                    .0
                    .CurrentHelpText()
                    .map(|s| bstr_string(&s))
                    .unwrap_or_default(),
            )
        };

        let handle = self.store.len();
        self.store.push(cached.0.clone());
        let mut node = Node {
            handle,
            pid: Some(self.target_pid),
            control_type,
            name,
            automation_id,
            help_text,
            value: None,
            enabled,
            secure: false,
            focused,
            rect,
            class_name,
            is_dialog,
            is_modal,
            offscreen,
            covered: false,
            children: Vec::new(),
        };

        if matches!(control_type, uia::control::EDIT | uia::control::COMBO_BOX) {
            // SAFETY: ValuePattern is queried only for a non-secure field;
            // its value is clipped before it can enter an element table.
            node.value = unsafe {
                cached
                    .0
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok()
                    .and_then(|p| p.CurrentValue().ok())
                    .map(|v| uia::clean(&bstr_string(&v), uia::MAX_VALUE_CHARS))
                    .filter(|v| !v.is_empty())
            };
        }

        if self.seen < MAX_NODES && depth < MAX_DEPTH {
            node.children = cached
                .children(MAX_NODES.saturating_sub(self.seen))
                .into_iter()
                .filter_map(|child| self.read(&child, depth + 1))
                .collect();
        }
        Some(node)
    }
}

fn capture_live(expected_foreground: u64) -> Result<LiveCapture, String> {
    if expected_foreground == 0 {
        return Err("uia: foreground window is unavailable".into());
    }
    if foreground() != expected_foreground {
        return Err("uia: foreground changed while taking the screenshot".into());
    }
    let window = hwnd(expected_foreground);
    let pid = pid_of(window);
    let start_time = process_start_time(pid).ok_or_else(|| "uia: target process is unavailable".to_string())?;
    let com = ComGuard::new()?;

    // SAFETY: COM is initialized for this call and the window is the sampled
    // foreground handle.
    let uia: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(err("CUIAutomation"))?;
    let cache = build_cache(&uia)?;
    // SAFETY: the foreground window is owned by the process instance checked
    // above; ElementFromHandleBuildCache may fail if it closed concurrently.
    let root = unsafe { uia.ElementFromHandleBuildCache(window, &cache) }
        .map_err(err("foreground window"))?;

    let mut reader = TreeReader {
        target_pid: pid,
        target_start: start_time,
        start_times: HashMap::from([(pid, Some(start_time))]),
        store: Vec::new(),
        seen: 0,
    };
    let roots = reader
        .read(&CachedElement(root), 0)
        .into_iter()
        .collect::<Vec<_>>();
    if foreground() != expected_foreground {
        return Err("uia: foreground changed while reading the element tree".into());
    }
    Ok(LiveCapture {
        raw: RawCapture {
            foreground: expected_foreground,
            pid,
            start_time,
            roots,
        },
        live: reader.store,
        _com: com,
    })
}

/// Read the currently focused window into a numbered, privacy-trimmed
/// snapshot bound to the screenshot region and encoded image size.
pub fn capture(
    expected_foreground: u64,
    region: [i32; 4],
    sent: (u32, u32),
) -> Result<Snapshot, String> {
    let view = uia::View {
        x: region[0],
        y: region[1],
        w: region[2].max(0) as u32,
        h: region[3].max(0) as u32,
        sent,
    };
    if expected_foreground == 0 || !view.valid() {
        return Err("uia: invalid screenshot view".into());
    }
    let live = capture_live(expected_foreground)?;
    Ok(uia::build_snapshot(&live.raw, region, sent))
}

fn build_cache(uia: &IUIAutomation) -> Result<IUIAutomationCacheRequest, String> {
    // SAFETY: cache request belongs to this thread's UIA client.
    unsafe {
        let cache = uia.CreateCacheRequest().map_err(err("cache request"))?;
        for id in CACHED_PROPERTIES {
            cache
                .AddProperty(UIA_PROPERTY_ID(id))
                .map_err(err("cache property"))?;
        }
        // Older Windows versions reject IsDialog; the modal and classic
        // dialog checks still classify a dialog window.
        for id in OPTIONAL_DIALOG_PROPERTIES {
            let _ = cache.AddProperty(UIA_PROPERTY_ID(id));
        }
        cache.SetTreeScope(TreeScope_Subtree).map_err(err("tree scope"))?;
        let condition = uia.ControlViewCondition().map_err(err("control view"))?;
        cache.SetTreeFilter(&condition).map_err(err("tree filter"))?;
        Ok(cache)
    }
}

fn value_state(
    element: &IUIAutomationElement,
) -> Result<(String, bool), &'static str> {
    // SAFETY: called only after a fresh, non-secure element was revalidated
    // and its ValuePattern was found.
    unsafe {
        let pattern = element
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .map_err(|_| "field_value_unavailable")?;
        let readonly = pattern
            .CurrentIsReadOnly()
            .map(|b| b.as_bool())
            .unwrap_or(true);
        let current = pattern.CurrentValue().map_err(|_| "field_value_unavailable")?;
        Ok((bstr_string(&current), readonly))
    }
}

fn apply_pattern(
    element: &IUIAutomationElement,
    plan: &Plan,
) -> Result<&'static str, &'static str> {
    // SAFETY: pattern calls on a freshly revalidated live element from the
    // foreground process instance.
    unsafe {
        match plan {
            Plan::Invoke => element
                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .and_then(|p| p.Invoke())
                .map(|_| "ax-press")
                .map_err(|_| "uia_action_refused"),
            Plan::Toggle => element
                .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                .and_then(|p| p.Toggle())
                .map(|_| "ax-press")
                .map_err(|_| "uia_action_refused"),
            Plan::Select => element
                .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
                .and_then(|p| p.Select())
                .map(|_| "ax-press")
                .map_err(|_| "uia_action_refused"),
            Plan::Expand => element
                .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                    UIA_ExpandCollapsePatternId,
                )
                .and_then(|p| p.Expand())
                .map(|_| "ax-press")
                .map_err(|_| "uia_action_refused"),
            Plan::DefaultAction => element
                .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                    UIA_LegacyIAccessiblePatternId,
                )
                .and_then(|p| p.DoDefaultAction())
                .map(|_| "ax-press")
                .map_err(|_| "uia_action_refused"),
            Plan::Focus => element
                .SetFocus()
                .map(|_| "ax-focus")
                .map_err(|_| "focus_refused"),
            Plan::SetValue(value) => element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|p| p.SetValue(&BSTR::from(value.as_str())))
                .map(|_| "ax-value")
                .map_err(|_| "uia_action_refused"),
            Plan::Fallback(_) => unreachable!("fallback is handled before apply_pattern"),
        }
    }
}

fn act(snapshot: &Snapshot, id: u32, intent: Intent<'_>) -> ActResult {
    let Some(old) = snapshot.get(id) else {
        return ActResult::Refused("unknown_element_id");
    };
    let live = match capture_live(snapshot.foreground) {
        Ok(live) => live,
        Err(_) if foreground() != snapshot.foreground => return ActResult::Stale("foreground_changed"),
        Err(_) => return ActResult::Stale("uia_unavailable"),
    };
    if live.raw.foreground != snapshot.foreground {
        return ActResult::Stale("foreground_changed");
    }
    if live.raw.pid != snapshot.pid || live.raw.start_time != snapshot.start_time {
        return ActResult::Stale("process_changed");
    }
    let current = uia::build_snapshot(&live.raw, snapshot.region, snapshot.sent);
    let mut now = match uia::match_element(old, &current) {
        Ok(element) => element.clone(),
        Err(why) => return ActResult::Stale(why),
    };
    let Some(element) = live.live.get(now.handle) else {
        return ActResult::Stale("element_missing");
    };
    now.patterns = live.patterns_for(&now);
    if foreground() != snapshot.foreground {
        return ActResult::Stale("foreground_changed");
    }

    match intent {
        Intent::Click => {
            let plan = uia::plan_click(&now, now.patterns);
            match plan {
                Plan::Fallback(kind) => return uia::fallback(kind, &now),
                plan => match apply_pattern(element, &plan) {
                    Ok(via) => ActResult::Done { via },
                    Err("focus_refused") => uia::fallback(FallbackKind::Focus, &now),
                    Err(why) => ActResult::Refused(why),
                },
            }
        }
        Intent::Focus => match apply_pattern(element, &Plan::Focus) {
            Ok(via) => ActResult::Done { via },
            Err(_) => uia::fallback(FallbackKind::Focus, &now),
        },
        Intent::Type(text) => {
            if now.secure {
                return ActResult::Refused("secure_field");
            }
            if !matches!(now.role.as_str(), "field" | "combobox" | "document") {
                return ActResult::Refused("element_takes_no_text");
            }
            let current_value = if now.patterns.value {
                match value_state(element) {
                    Ok((_value, true)) => return ActResult::Refused("field_read_only"),
                    Ok((value, false)) => Some(value),
                    Err(_) => return ActResult::Refused("field_value_unavailable"),
                }
            } else {
                None
            };
            let plan = match uia::plan_type(&now, now.patterns, current_value.as_deref(), text) {
                Ok(plan) => plan,
                Err(why) => return ActResult::Refused(why),
            };
            match plan {
                // Text without ValuePattern still needs real keyboard input;
                // focus first, then let the executor send keys at the checked
                // centre if focus could not be established through UIA.
                Plan::Focus => {
                    let focused = apply_pattern(element, &Plan::Focus).is_ok();
                    uia::fallback(FallbackKind::Type { focused }, &now)
                }
                Plan::Fallback(kind) => uia::fallback(kind, &now),
                plan => match apply_pattern(element, &plan) {
                    Ok(via) => ActResult::Done { via },
                    Err(why) => ActResult::Refused(why),
                },
            }
        }
    }
}

/// Revalidate and click one numbered element from a screenshot snapshot.
pub fn click(snapshot: &Snapshot, id: u32) -> ActResult {
    act(snapshot, id, Intent::Click)
}

/// Revalidate and focus one numbered element from a screenshot snapshot.
pub fn focus(snapshot: &Snapshot, id: u32) -> ActResult {
    act(snapshot, id, Intent::Focus)
}

/// Revalidate and enter text into one non-secure element. When no
/// ValuePattern exists, the result asks the executor to send real keys.
pub fn type_text(snapshot: &Snapshot, id: u32, text: &str) -> ActResult {
    act(snapshot, id, Intent::Type(text))
}

// Compile-time guarantees that the pure property ids match the SDK.
const _: () = {
    assert!(UIA_BoundingRectanglePropertyId.0 == BOUNDING_RECTANGLE);
    assert!(UIA_ProcessIdPropertyId.0 == PROCESS_ID);
    assert!(UIA_ControlTypePropertyId.0 == CONTROL_TYPE);
    assert!(UIA_NamePropertyId.0 == 30005);
    assert!(UIA_HasKeyboardFocusPropertyId.0 == HAS_KEYBOARD_FOCUS);
    assert!(UIA_IsEnabledPropertyId.0 == IS_ENABLED);
    assert!(UIA_AutomationIdPropertyId.0 == 30011);
    assert!(UIA_HelpTextPropertyId.0 == 30013);
    assert!(UIA_IsPasswordPropertyId.0 == IS_PASSWORD);
    assert!(UIA_IsOffscreenPropertyId.0 == IS_OFFSCREEN);
    assert!(UIA_ClassNamePropertyId.0 == CLASS_NAME);
    assert!(UIA_WindowIsModalPropertyId.0 == WINDOW_IS_MODAL);
    assert!(UIA_IsDialogPropertyId.0 == IS_DIALOG);
};
