// Use the host's libnm on a worker with its own GLib context. The UI sees only
// owned network descriptors and fixed messages, never daemon errors or secrets.
use crate::wifi::{Network, Password, Security};
use std::{ffi::{CStr, c_char, c_int, c_uint, c_void}, ptr::null_mut,
          thread, time::{Duration, Instant}};

type Ptr = *mut c_void;
type Error = *mut c_void;
type Callback = unsafe extern "C" fn(Ptr, Ptr, Ptr);
type Result<T> = std::result::Result<T, &'static str>;
const NIL: Ptr = null_mut();

#[repr(C)]
struct PtrArray {
    data: *const Ptr,
    len: c_uint,
}

#[link(name = "libnm.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn nm_client_new_async(cancel: Ptr, callback: Callback, data: Ptr);
    fn nm_client_new_finish(result: Ptr, error: *mut Error) -> Ptr;
    fn nm_client_get_context_busy_watcher(client: Ptr) -> Ptr;
    fn nm_client_get_nm_running(client: Ptr) -> c_int;
    fn nm_client_wireless_get_enabled(client: Ptr) -> c_int;
    fn nm_client_get_devices(client: Ptr) -> *const PtrArray;
    fn nm_device_get_device_type(device: Ptr) -> c_uint;
    fn nm_device_get_managed(device: Ptr) -> c_int;
    fn nm_device_get_state(device: Ptr) -> c_uint;
    fn nm_device_get_iface(device: Ptr) -> *const c_char;
    fn nm_device_get_available_connections(device: Ptr) -> *const PtrArray;
    fn nm_device_wifi_get_access_points(device: Ptr) -> *const PtrArray;
    fn nm_device_wifi_get_active_access_point(device: Ptr) -> Ptr;
    fn nm_device_wifi_get_last_scan(device: Ptr) -> i64;
    fn nm_device_wifi_request_scan_async(device: Ptr, cancel: Ptr, callback: Callback, data: Ptr);
    fn nm_device_wifi_request_scan_finish(device: Ptr, result: Ptr, error: *mut Error) -> c_int;
    fn nm_access_point_get_mode(ap: Ptr) -> c_uint;
    fn nm_access_point_get_flags(ap: Ptr) -> c_uint;
    fn nm_access_point_get_wpa_flags(ap: Ptr) -> c_uint;
    fn nm_access_point_get_rsn_flags(ap: Ptr) -> c_uint;
    fn nm_access_point_get_ssid(ap: Ptr) -> Ptr;
    fn nm_access_point_get_bssid(ap: Ptr) -> *const c_char;
    fn nm_access_point_get_strength(ap: Ptr) -> u8;
    fn nm_access_point_connection_valid(ap: Ptr, connection: Ptr) -> c_int;
    fn nm_connection_get_uuid(connection: Ptr) -> *const c_char;
    fn nm_object_get_path(object: Ptr) -> *const c_char;
    fn nm_simple_connection_new() -> Ptr;
    fn nm_setting_connection_new() -> Ptr;
    fn nm_setting_connection_add_permission(setting: Ptr, kind: *const c_char,
                                            user: *const c_char, detail: *const c_char) -> c_int;
    fn nm_setting_wireless_security_new() -> Ptr;
    fn nm_connection_add_setting(connection: Ptr, setting: Ptr);
    fn nm_client_activate_connection_async(client: Ptr, connection: Ptr, device: Ptr, ap: *const c_char,
                                           cancel: Ptr, callback: Callback, data: Ptr);
    fn nm_client_activate_connection_finish(client: Ptr, result: Ptr, error: *mut Error) -> Ptr;
    fn nm_client_add_and_activate_connection2(client: Ptr, connection: Ptr, device: Ptr, ap: *const c_char,
                                             options: Ptr, cancel: Ptr, callback: Callback, data: Ptr);
    fn nm_client_add_and_activate_connection2_finish(client: Ptr, result: Ptr, options: *mut Ptr,
                                                    error: *mut Error) -> Ptr;
    fn nm_active_connection_get_state(active: Ptr) -> c_uint;
    fn nm_active_connection_get_state_reason(active: Ptr) -> c_uint;
    fn nm_active_connection_get_connection(active: Ptr) -> Ptr;
    fn nm_client_deactivate_connection_async(client: Ptr, active: Ptr, cancel: Ptr, callback: Callback, data: Ptr);
    fn nm_client_deactivate_connection_finish(client: Ptr, result: Ptr, error: *mut Error) -> c_int;
    fn nm_remote_connection_save_async(connection: Ptr, cancel: Ptr, callback: Callback, data: Ptr);
    fn nm_remote_connection_save_finish(connection: Ptr, result: Ptr, error: *mut Error) -> c_int;
}

#[link(name = "libglib-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn g_main_context_new() -> Ptr;
    fn g_main_context_push_thread_default(context: Ptr);
    fn g_main_context_pop_thread_default(context: Ptr);
    fn g_main_context_unref(context: Ptr);
    fn g_main_context_iteration(context: Ptr, block: c_int) -> c_int;
    fn g_bytes_get_data(bytes: Ptr, length: *mut usize) -> *const u8;
    fn g_variant_new_parsed(format: *const c_char, ...) -> Ptr;
    fn g_variant_ref_sink(variant: Ptr) -> Ptr;
    fn g_variant_unref(variant: Ptr);
    fn g_error_free(error: Error);
    fn g_get_user_name() -> *const c_char;
    fn g_free(data: Ptr);
}

#[link(name = "libgobject-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn g_object_ref(object: Ptr) -> Ptr;
    fn g_object_unref(object: Ptr);
    fn g_object_add_weak_pointer(object: Ptr, location: *mut Ptr);
    fn g_object_set(object: Ptr, name: *const c_char, ...);
}

#[link(name = "libgio-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn g_cancellable_new() -> Ptr;
    fn g_cancellable_cancel(cancel: Ptr);
    fn g_dbus_error_get_remote_error(error: Error) -> *mut c_char;
}

struct Object(Ptr);
impl Drop for Object {
    fn drop(&mut self) { unsafe { g_object_unref(self.0); } }
}

struct Context(Ptr);
impl Context {
    unsafe fn open() -> Self {
        unsafe {
            let context = g_main_context_new();
            g_main_context_push_thread_default(context);
            Self(context)
        }
    }

    unsafe fn tick(&self) {
        // Bound each pass even if NetworkManager is producing many signals.
        unsafe { for _ in 0..32 { if g_main_context_iteration(self.0, 0) == 0 { break; } } }
    }

    unsafe fn wait(
        &self,
        seconds: u64,
        start: impl FnOnce(Ptr, Callback, Ptr),
    ) -> Result<Object> {
        unsafe extern "C" fn complete(_: Ptr, result: Ptr, data: Ptr) {
            unsafe { *data.cast::<Ptr>() = g_object_ref(result); }
        }
        unsafe {
            let cancel = Object(g_cancellable_new());
            let mut result = NIL;
            let deadline = Instant::now() + Duration::from_secs(seconds);
            let mut timed_out = false;
            start(cancel.0, complete, (&raw mut result).cast());
            while result.is_null() {
                self.tick();
                if result.is_null() {
                    if !timed_out && Instant::now() >= deadline {
                        g_cancellable_cancel(cancel.0);
                        timed_out = true;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            }
            let result = Object(result);
            if timed_out { Err("NetworkManager request timed out") } else { Ok(result) }
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        unsafe {
            g_main_context_pop_thread_default(self.0);
            g_main_context_unref(self.0);
        }
    }
}

unsafe fn error_message(error: Error, fallback: &'static str) -> &'static str {
    if error.is_null() { return fallback; }
    unsafe {
        let name = g_dbus_error_get_remote_error(error);
        let denied = !name.is_null() && {
            let name = CStr::from_ptr(name).to_bytes();
            name.ends_with(b".PermissionDenied") || name.ends_with(b".AccessDenied")
                || name.ends_with(b".NotAuthorized")
        };
        g_free(name.cast());
        g_error_free(error);
        if denied { "Ask your administrator for Wi-Fi access" } else { fallback }
    }
}

struct Client<'a>(Ptr, &'a Context);
impl Drop for Client<'_> {
    fn drop(&mut self) {
        unsafe {
            let mut busy = nm_client_get_context_busy_watcher(self.0);
            g_object_add_weak_pointer(busy, &raw mut busy);
            g_object_unref(self.0);
            // libnm cancels outstanding calls during unref. Drain their callbacks
            // before releasing this private context.
            while !busy.is_null() { g_main_context_iteration(self.1.0, 1); }
        }
    }
}

unsafe fn client(context: &Context) -> Result<Client<'_>> {
    unsafe {
        let result = context.wait(8, |cancel, done, data| nm_client_new_async(cancel, done, data))?;
        let client = nm_client_new_finish(result.0, null_mut());
        if client.is_null() { return Err("NetworkManager unavailable"); }
        let client = Client(client, context);
        if nm_client_get_nm_running(client.0) == 0 { return Err("NetworkManager unavailable"); }
        if nm_client_wireless_get_enabled(client.0) == 0 { return Err("Wi-Fi is off"); }
        Ok(client)
    }
}

unsafe fn array(values: *const PtrArray) -> impl Iterator<Item = Ptr> {
    let (data, len) = unsafe {
        if values.is_null() { (null_mut::<Ptr>().cast_const(), 0) } else { ((*values).data, (*values).len) }
    };
    // The iterator is consumed before any context dispatch can change libnm's arrays.
    (0..len as usize).map(move |i| unsafe { *data.add(i) })
}

unsafe fn text(value: *const c_char) -> String {
    if value.is_null() { String::new() } else { unsafe { CStr::from_ptr(value) }.to_string_lossy().into_owned() }
}

unsafe fn devices(client: Ptr) -> impl Iterator<Item = Ptr> {
    unsafe { array(nm_client_get_devices(client)) }.filter(|&device| unsafe {
        // Wi-Fi (2), managed and at least in the disconnected state (30).
        nm_device_get_device_type(device) == 2 && nm_device_get_managed(device) != 0 &&
            nm_device_get_state(device) >= 30
    })
}

unsafe fn aps(device: Ptr) -> impl Iterator<Item = Ptr> {
    unsafe { array(nm_device_wifi_get_access_points(device)) }
        .filter(|&ap| unsafe { nm_access_point_get_mode(ap) == 2 }) // Infrastructure
}

unsafe fn describe(ap: Ptr) -> Option<(Vec<u8>, Security)> {
    unsafe {
        let bytes = nm_access_point_get_ssid(ap);
        if bytes.is_null() { return None; }
        let mut len = 0;
        let data = g_bytes_get_data(bytes, &mut len);
        if !(1..=32).contains(&len) || data.is_null() { return None; }
        let ssid = std::slice::from_raw_parts(data, len).to_vec();
        if ssid.iter().all(|&byte| byte == 0) { return None; }
        let security_flags = nm_access_point_get_wpa_flags(ap) | nm_access_point_get_rsn_flags(ap);
        let security = if security_flags & 0x100 != 0 { Security::Psk }
            else if security_flags & 0x400 != 0 { Security::Sae }
            else if security_flags == 0 && nm_access_point_get_flags(ap) & 1 == 0 { Security::Open }
            else { Security::Other };
        Some((ssid, security))
    }
}

unsafe fn profiles(device: Ptr, ap: Ptr) -> impl Iterator<Item = Ptr> {
    unsafe { array(nm_device_get_available_connections(device)) }
        .filter(move |&profile| unsafe { nm_access_point_connection_valid(ap, profile) != 0 })
}

pub fn scan() -> Result<Vec<Network>> {
    // All GLib pointers below are thread-confined and live under the client reference.
    unsafe {
        let context = Context::open();
        let client = client(&context)?;
        let device = devices(client.0).max_by_key(|&device| !nm_device_wifi_get_active_access_point(device).is_null())
            .ok_or("No usable Wi-Fi adapter")?;
        let device_ref = Object(g_object_ref(device));
        let before = nm_device_wifi_get_last_scan(device);
        let result = context.wait(8, |cancel, done, data| nm_device_wifi_request_scan_async(device_ref.0, cancel, done, data))?;
        let mut error = NIL;
        let scan_error = if nm_device_wifi_request_scan_finish(device, result.0, &mut error) != 0 {
            let deadline = Instant::now() + Duration::from_secs(8);
            while nm_device_wifi_get_last_scan(device) == before && Instant::now() < deadline {
                context.tick();
                thread::sleep(Duration::from_millis(50));
            }
            (nm_device_wifi_get_last_scan(device) == before).then_some("Wi-Fi scan timed out")
        } else { Some(error_message(error, "Wi-Fi scan unavailable")) };
        let active = nm_device_wifi_get_active_access_point(device);
        let iface = text(nm_device_get_iface(device));
        let mut networks = Vec::new();
        for ap in aps(device) {
            let Some((ssid, security)) = describe(ap) else { continue; };
            let mut matching = profiles(device, ap);
            let profile = matching.next().map(|profile| text(nm_connection_get_uuid(profile)));
            networks.push(Network {
                ssid, security, device: iface.clone(), bssid: text(nm_access_point_get_bssid(ap)),
                strength: nm_access_point_get_strength(ap), connected: ap == active,
                profile, ambiguous: matching.next().is_some(),
            });
        }
        networks.sort_by_key(|network| std::cmp::Reverse((
            network.connected, network.profile.is_some() && !network.ambiguous, network.strength
        )));
        let mut seen = std::collections::HashSet::new();
        networks.retain(|network| seen.insert((network.ssid.clone(), network.security as u8)));
        if let Some(message) = scan_error {
            if networks.is_empty() { return Err(message); }
        }
        Ok(networks)
    }
}

pub fn connect(network: Network, password: Option<Password>) -> Result<&'static str> {
    unsafe {
        let context = Context::open();
        let client = client(&context)?;
        let device = devices(client.0).find(|&device| text(nm_device_get_iface(device)) == network.device)
            .ok_or("Wi-Fi adapter unavailable")?;
        let ap = aps(device).find(|&ap| text(nm_access_point_get_bssid(ap)) == network.bssid &&
            describe(ap).is_some_and(|(ssid, security)| ssid == network.ssid && security == network.security))
            .ok_or("Network changed. Scan again.")?;
        if ap == nm_device_wifi_get_active_access_point(device) { return Ok("Already connected"); }
        let mut candidates = profiles(device, ap);
        let profile = candidates.next();
        if candidates.next().is_some() ||
            profile.map(|profile| text(nm_connection_get_uuid(profile))) != network.profile {
            return Err("Saved profiles changed. Scan again.");
        }
        let path = nm_object_get_path(ap);
        let mut error = NIL;
        let active = if let Some(profile) = profile {
            let result = context.wait(20, |cancel, done, data| {
                nm_client_activate_connection_async(client.0, profile, device, path, cancel, done, data);
            })?;
            nm_client_activate_connection_finish(client.0, result.0, &mut error)
        } else {
            let connection = Object(nm_simple_connection_new());
            let settings = nm_setting_connection_new();
            nm_connection_add_setting(connection.0, settings);
            // A user-owned profile uses NetworkManager's normal modify-own
            // authorization and avoids creating a system-wide profile.
            if nm_setting_connection_add_permission(settings, c"user".as_ptr(), g_get_user_name(),
                                                    std::ptr::null()) == 0 {
                return Err("Could not create a user Wi-Fi profile");
            }
            if let Some(password) = password {
                let setting = nm_setting_wireless_security_new();
                let key_mgmt = if network.security == Security::Sae { c"sae" } else { c"wpa-psk" };
                g_object_set(setting, c"key-mgmt".as_ptr(), key_mgmt.as_ptr(),
                             c"psk".as_ptr(), password.as_ptr(), std::ptr::null::<c_char>());
                nm_connection_add_setting(connection.0, setting);
            }
            // Failed new activations leave no persistent profile.
            let options = g_variant_ref_sink(g_variant_new_parsed(c"{'persist': <'volatile'>}".as_ptr()));
            let result = context.wait(20, |cancel, done, data| {
                nm_client_add_and_activate_connection2(client.0, connection.0, device, path,
                                                       options, cancel, done, data);
            });
            g_variant_unref(options);
            nm_client_add_and_activate_connection2_finish(client.0, result?.0, null_mut(), &mut error)
        };
        if active.is_null() { return Err(error_message(error, "NetworkManager could not connect")); }
        let active = Object(active);
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            context.tick();
            match nm_active_connection_get_state(active.0) {
                2 => break, // Activated
                3 | 4 => return Err(match nm_active_connection_get_state_reason(active.0) {
                    9 | 10 if profile.is_some() => "Saved credentials unavailable",
                    9 | 10 => "Authentication failed",
                    _ => "Connection failed",
                }),
                _ if Instant::now() >= deadline => {
                    // This object identifies only the activation started above.
                    let stopped = context.wait(5, |cancel, done, data| {
                        nm_client_deactivate_connection_async(client.0, active.0, cancel, done, data);
                    });
                    if let Ok(result) = stopped {
                        nm_client_deactivate_connection_finish(client.0, result.0, null_mut());
                    }
                    return Err("Connection timed out");
                }
                _ => thread::sleep(Duration::from_millis(50)),
            }
        }
        if profile.is_some() { return Ok("Connected"); }
        let remote = nm_active_connection_get_connection(active.0);
        if remote.is_null() { return Ok("Connected for this session"); }
        let remote = Object(g_object_ref(remote));
        let saved = context.wait(10, |cancel, done, data| nm_remote_connection_save_async(remote.0, cancel, done, data));
        if saved.is_ok_and(|result| nm_remote_connection_save_finish(remote.0, result.0, null_mut()) != 0) {
            Ok("Connected and saved")
        } else {
            Ok("Connected for this session")
        }
    }
}
