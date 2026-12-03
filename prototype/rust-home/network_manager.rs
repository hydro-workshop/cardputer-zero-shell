// Use the host's libnm on a worker with its own GLib context. The UI sees only
// owned network descriptors and fixed messages, never daemon errors or secrets.
use crate::wifi::{Active, Connection, Network, Password, SavedAction, SavedNetwork, Security};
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
    fn nm_client_get_dbus_name_owner(client: Ptr) -> *const c_char;
    fn nm_client_get_connections(client: Ptr) -> *const PtrArray;
    fn nm_client_get_active_connections(client: Ptr) -> *const PtrArray;
    fn nm_client_get_devices(client: Ptr) -> *const PtrArray;
    fn nm_device_get_device_type(device: Ptr) -> c_uint;
    fn nm_device_get_managed(device: Ptr) -> c_int;
    fn nm_device_get_state(device: Ptr) -> c_uint;
    fn nm_device_get_iface(device: Ptr) -> *const c_char;
    fn nm_device_get_active_connection(device: Ptr) -> Ptr;
    fn nm_device_connection_valid(device: Ptr, connection: Ptr) -> c_int;
    fn nm_device_disconnect_async(device: Ptr, cancel: Ptr, callback: Callback, data: Ptr);
    fn nm_device_disconnect_finish(device: Ptr, result: Ptr, error: *mut Error) -> c_int;
    fn nm_device_get_available_connections(device: Ptr) -> *const PtrArray;
    fn nm_device_wifi_get_mode(device: Ptr) -> c_uint;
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
    fn nm_connection_get_connection_type(connection: Ptr) -> *const c_char;
    fn nm_connection_get_id(connection: Ptr) -> *const c_char;
    fn nm_connection_get_setting_connection(connection: Ptr) -> Ptr;
    fn nm_connection_get_setting_wireless(connection: Ptr) -> Ptr;
    fn nm_connection_to_dbus(connection: Ptr, flags: c_uint) -> Ptr;
    fn nm_connection_get_uuid(connection: Ptr) -> *const c_char;
    fn nm_object_get_path(object: Ptr) -> *const c_char;
    fn nm_simple_connection_new_clone(connection: Ptr) -> Ptr;
    fn nm_setting_wireless_get_mode(setting: Ptr) -> *const c_char;
    fn nm_setting_wireless_get_ssid(setting: Ptr) -> Ptr;
    fn nm_setting_connection_get_autoconnect(setting: Ptr) -> c_int;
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
    fn nm_active_connection_get_uuid(active: Ptr) -> *const c_char;
    fn nm_active_connection_get_state(active: Ptr) -> c_uint;
    fn nm_active_connection_get_state_reason(active: Ptr) -> c_uint;
    fn nm_active_connection_get_connection(active: Ptr) -> Ptr;
    fn nm_client_deactivate_connection_async(client: Ptr, active: Ptr, cancel: Ptr, callback: Callback, data: Ptr);
    fn nm_client_deactivate_connection_finish(client: Ptr, result: Ptr, error: *mut Error) -> c_int;
    fn nm_remote_connection_get_flags(connection: Ptr) -> c_uint;
    fn nm_remote_connection_get_filename(connection: Ptr) -> *const c_char;
    fn nm_remote_connection_get_version_id(connection: Ptr) -> u64;
    fn nm_remote_connection_update2(connection: Ptr, settings: Ptr, flags: c_uint, args: Ptr,
                                    cancel: Ptr, callback: Callback, data: Ptr);
    fn nm_remote_connection_update2_finish(connection: Ptr, result: Ptr, error: *mut Error) -> Ptr;
    fn nm_remote_connection_delete_async(connection: Ptr, cancel: Ptr, callback: Callback, data: Ptr);
    fn nm_remote_connection_delete_finish(connection: Ptr, result: Ptr, error: *mut Error) -> c_int;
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
        Ok(client)
    }
}

// Use only information about the active infrastructure station. The saved
// connection ID is a user-facing profile name, not a broadcast SSID.
pub fn home_status(rx: std::sync::mpsc::Receiver<()>,
                   tx: std::sync::mpsc::Sender<Option<crate::status::HomeNetwork>>) {
    unsafe {
        let context = Context::open();
        let mut nm = None;
        while rx.recv().is_ok() {
            if nm.is_some() { context.tick(); }
            // Reconnect after the daemon disappears without reopening on
            // normal refreshes.
            if nm.as_ref().is_some_and(|Client(raw, _)| nm_client_get_nm_running(*raw) == 0) {
                nm = None;
            }
            if nm.is_none() { nm = client(&context).ok(); }
            let info = nm.as_ref().and_then(|Client(raw, _)| active_wifi(*raw));
            if tx.send(info).is_err() { break; }
        }
    }
}

unsafe fn active_wifi(client: Ptr) -> Option<crate::status::HomeNetwork> {
    use crate::status::{HomeNetwork, ssid_label};
    unsafe {
        if nm_client_wireless_get_enabled(client) == 0 { return Some(HomeNetwork::Offline); }
        let mut managed = false;
        let mut fallback = None;
        for device in devices(client) {
            managed = true;
            let activation = nm_device_get_active_connection(device);
            let ap = nm_device_wifi_get_active_access_point(device);
            if !ap.is_null() && nm_access_point_get_mode(ap) == 2 {
                let ssid = ssid_bytes(nm_access_point_get_ssid(ap)).and_then(|bytes| ssid_label(&bytes));
                let strength = Some(nm_access_point_get_strength(ap).min(100));
                if ssid.is_some() { return Some(HomeNetwork::Active { ssid, strength }); }
                fallback = Some(HomeNetwork::Active { ssid: None, strength });
            }
            if !activation.is_null() && nm_active_connection_get_state(activation) == 2 {
                let profile = nm_active_connection_get_connection(activation);
                let ssid = if profile.is_null() { None } else {
                    profile_ssid(profile).and_then(|bytes| ssid_label(&bytes))
                };
                let strength = (!ap.is_null() && nm_access_point_get_mode(ap) == 2)
                    .then(|| nm_access_point_get_strength(ap).min(100));
                if ssid.is_some() { return Some(HomeNetwork::Active { ssid, strength }); }
                if fallback.is_none() { fallback = Some(HomeNetwork::Active { ssid: None, strength }); }
            }
        }
        fallback.or_else(|| managed.then_some(HomeNetwork::Offline))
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

unsafe fn ssid_bytes(bytes: Ptr) -> Option<Vec<u8>> {
    unsafe {
        if bytes.is_null() { return None; }
        let mut len = 0;
        let data = g_bytes_get_data(bytes, &mut len);
        if !(1..=32).contains(&len) || data.is_null() { return None; }
        let ssid = std::slice::from_raw_parts(data, len);
        ssid.iter().any(|&byte| byte != 0).then(|| ssid.to_vec())
    }
}

unsafe fn describe(ap: Ptr) -> Option<(Vec<u8>, Security)> {
    unsafe {
        let ssid = ssid_bytes(nm_access_point_get_ssid(ap))?;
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
        if nm_client_wireless_get_enabled(client.0) == 0 { return Err("Wi-Fi is off"); }
        let device = devices(client.0).max_by_key(|&device| device_activation(client.0, device).is_some())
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
        let active_ap = nm_device_wifi_get_active_access_point(device);
        let active = device_activation(client.0, device);
        let iface = text(nm_device_get_iface(device));
        let mut networks = Vec::new();
        for ap in aps(device) {
            let Some((ssid, security)) = describe(ap) else { continue; };
            let mut matching = profiles(device, ap);
            let profile = matching.next().map(|profile| text(nm_connection_get_uuid(profile)));
            networks.push(Network {
                ssid, security, device: iface.clone(), bssid: text(nm_access_point_get_bssid(ap)),
                strength: nm_access_point_get_strength(ap), active: if ap == active_ap { active.clone() } else { None },
                profile, ambiguous: matching.next().is_some(),
            });
        }
        if let Some(active) = active.filter(|_| !networks.iter().any(|row| row.active.is_some())) {
            // A client activation can outlive NetworkManager's visible AP entry.
            let connection = nm_active_connection_get_connection(nm_device_get_active_connection(device));
            let ssid = if connection.is_null() { None } else { profile_ssid(connection) };
            networks.push(Network {
                ssid: ssid.unwrap_or_else(|| b"Connected Wi-Fi".to_vec()), security: Security::Other,
                device: iface, bssid: String::new(), strength: 0, profile: Some(active.uuid.clone()),
                active: Some(active), ambiguous: false,
            });
        }
        networks.sort_by_key(|network| std::cmp::Reverse((
            network.active.is_some(), network.profile.is_some() && !network.ambiguous, network.strength
        )));
        let mut seen = std::collections::HashSet::new();
        networks.retain(|network| seen.insert((network.ssid.clone(), network.security as u8)));
        if let Some(message) = scan_error {
            if networks.is_empty() { return Err(message); }
        }
        Ok(networks)
    }
}

pub fn connect(network: Network, password: Option<Password>) -> Result<Connection> {
    unsafe {
        let context = Context::open();
        let client = client(&context)?;
        if nm_client_wireless_get_enabled(client.0) == 0 { return Err("Wi-Fi is off"); }
        let device = devices(client.0).find(|&device| text(nm_device_get_iface(device)) == network.device)
            .ok_or("Wi-Fi adapter unavailable")?;
        let ap = aps(device).find(|&ap| text(nm_access_point_get_bssid(ap)) == network.bssid &&
            describe(ap).is_some_and(|(ssid, security)| ssid == network.ssid && security == network.security))
            .ok_or("Network changed. Scan again.")?;
        if ap == nm_device_wifi_get_active_access_point(device) {
            if let Some(active) = device_activation(client.0, device) {
                return Ok(Connection { active, message: "Already connected", saved: network.profile });
            }
        }
        let mut candidates = profiles(device, ap);
        let profile = candidates.next();
        if candidates.next().is_some() ||
            profile.map(|profile| text(nm_connection_get_uuid(profile))) != network.profile {
            return Err("Saved profiles changed. Scan again.");
        }
        let active = if let Some(profile) = profile {
            activate(&context, client.0, profile, device, ap)?
        } else {
            let path = nm_object_get_path(ap);
            let mut error = NIL;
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
            let active = nm_client_add_and_activate_connection2_finish(client.0, result?.0, null_mut(), &mut error);
            if active.is_null() { return Err(error_message(error, "NetworkManager could not connect")); }
            Object(active)
        };
        wait_activated(&context, client.0, &active, profile.is_some())?;
        let identity = activation_identity(client.0, active.0).ok_or("Connection is no longer active")?;
        let remote = nm_active_connection_get_connection(active.0);
        let mut result = Connection { active: identity, message: "Connected", saved: network.profile };
        if profile.is_none() {
            result.message = "Connected for this session";
            if !remote.is_null() {
                let remote = Object(g_object_ref(remote));
                let saved = context.wait(10, |cancel, done, data| nm_remote_connection_save_async(remote.0, cancel, done, data));
                if saved.is_ok_and(|reply| nm_remote_connection_save_finish(remote.0, reply.0, null_mut()) != 0) {
                    result.message = "Connected and saved";
                    result.saved = Some(result.active.uuid.clone());
                }
            }
        }
        Ok(result)
    }
}

unsafe fn activate(context: &Context, client: Ptr, profile: Ptr, device: Ptr, ap: Ptr) -> Result<Object> {
    unsafe {
        let reply = context.wait(20, |cancel, done, data| {
            nm_client_activate_connection_async(client, profile, device, nm_object_get_path(ap), cancel, done, data);
        })?;
        let mut error = NIL;
        let active = nm_client_activate_connection_finish(client, reply.0, &mut error);
        if active.is_null() { return Err(error_message(error, "NetworkManager could not connect")); }
        Ok(Object(active))
    }
}

unsafe fn wait_activated(context: &Context, client: Ptr, active: &Object, saved: bool) -> Result<()> {
    unsafe {
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            context.tick();
            match nm_active_connection_get_state(active.0) {
                2 => return Ok(()), // Activated
                3 | 4 => return Err(match nm_active_connection_get_state_reason(active.0) {
                    9 | 10 if saved => "Saved credentials unavailable",
                    9 | 10 => "Authentication failed",
                    _ => "Connection failed",
                }),
                _ if Instant::now() >= deadline => {
                    // This object identifies only the activation started above.
                    let stopped = context.wait(5, |cancel, done, data| {
                        nm_client_deactivate_connection_async(client, active.0, cancel, done, data);
                    });
                    if let Ok(result) = stopped {
                        nm_client_deactivate_connection_finish(client, result.0, null_mut());
                    }
                    return Err("Connection timed out");
                }
                _ => thread::sleep(Duration::from_millis(50)),
            }
        }
    }
}

unsafe fn activation_identity(client: Ptr, activation: Ptr) -> Option<Active> {
    unsafe {
        if activation.is_null() || nm_active_connection_get_state(activation) != 2 { return None; }
        let identity = Active {
            owner: text(nm_client_get_dbus_name_owner(client)),
            path: text(nm_object_get_path(activation)),
            uuid: text(nm_active_connection_get_uuid(activation)),
        };
        (!identity.owner.is_empty() && !identity.path.is_empty() && !identity.uuid.is_empty()).then_some(identity)
    }
}

unsafe fn device_activation(client: Ptr, device: Ptr) -> Option<Active> {
    unsafe {
        if nm_device_wifi_get_mode(device) == 3 { return None; } // Do not manage hotspots here.
        activation_identity(client, nm_device_get_active_connection(device))
    }
}

pub fn disconnect(network: Network) -> Result<&'static str> {
    unsafe {
        let expected = network.active.ok_or("Connection changed. Scan again.")?;
        let context = Context::open();
        let client = client(&context)?;
        let device = devices(client.0)
            .find(|&device| text(nm_device_get_iface(device)) == network.device)
            .ok_or("Wi-Fi adapter unavailable")?;
        if device_activation(client.0, device).as_ref() != Some(&expected) {
            return Err("Connection changed. Scan again.");
        }
        let device = Object(g_object_ref(device));
        // Device.Disconnect holds off all automatic activations on this adapter
        // until a manual activation, without modifying any saved profile.
        let reply = context.wait(15, |cancel, done, data| nm_device_disconnect_async(device.0, cancel, done, data))?;
        let mut error = NIL;
        if nm_device_disconnect_finish(device.0, reply.0, &mut error) == 0 {
            return Err(error_message(error, "Could not disconnect"));
        }
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            context.tick();
            if nm_device_get_active_connection(device.0).is_null() { return Ok("Disconnected"); }
            if Instant::now() >= deadline { return Err("Disconnect pending. Scan again."); }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

unsafe fn profile_ssid(profile: Ptr) -> Option<Vec<u8>> {
    unsafe {
        if text(nm_connection_get_connection_type(profile)) != "802-11-wireless" { return None; }
        let wifi = nm_connection_get_setting_wireless(profile);
        if wifi.is_null() { return None; }
        let mode = text(nm_setting_wireless_get_mode(wifi));
        if !mode.is_empty() && mode != "infrastructure" { return None; }
        ssid_bytes(nm_setting_wireless_get_ssid(wifi))
    }
}

unsafe fn saved_profiles(client: Ptr) -> impl Iterator<Item = Ptr> {
    unsafe { array(nm_client_get_connections(client)) }.filter(|&profile| unsafe {
        // Only actual file-backed profiles, excluding generated, volatile and
        // external connections. In-memory-only profiles should stay that way.
        nm_remote_connection_get_flags(profile) & 0x0e == 0
            && !text(nm_remote_connection_get_filename(profile)).is_empty()
            && profile_ssid(profile).is_some()
    })
}

unsafe fn profile_active(client: Ptr, profile: Ptr) -> bool {
    unsafe {
        array(nm_client_get_active_connections(client))
            .any(|active| nm_active_connection_get_connection(active) == profile
                && matches!(nm_active_connection_get_state(active), 1 | 2 | 3))
    }
}

unsafe fn profile_ap(client: Ptr, profile: Ptr) -> Option<(Ptr, Ptr)> {
    unsafe {
        if nm_client_wireless_get_enabled(client) == 0 { return None; }
        devices(client)
            .filter(|&device| nm_device_wifi_get_mode(device) != 3 && nm_device_connection_valid(device, profile) != 0)
            .flat_map(|device| aps(device).map(move |ap| (device, ap)))
            .filter(|&(_, ap)| nm_access_point_connection_valid(ap, profile) != 0)
            .max_by_key(|&(_, ap)| nm_access_point_get_strength(ap))
    }
}

pub fn saved_networks() -> Result<Vec<SavedNetwork>> {
    unsafe {
        let context = Context::open();
        let client = client(&context)?;
        let owner = text(nm_client_get_dbus_name_owner(client.0));
        let mut list: Vec<_> = saved_profiles(client.0).map(|profile| SavedNetwork {
            uuid: text(nm_connection_get_uuid(profile)),
            path: text(nm_object_get_path(profile)),
            owner: owner.clone(),
            version: nm_remote_connection_get_version_id(profile),
            name: text(nm_connection_get_id(profile)),
            autojoin: nm_setting_connection_get_autoconnect(nm_connection_get_setting_connection(profile)) != 0,
            active: profile_active(client.0, profile),
            available: profile_ap(client.0, profile).is_some(),
        }).filter(|profile| !profile.uuid.is_empty()).collect();
        list.sort_by(|left, right| (&left.name, &left.uuid).cmp(&(&right.name, &right.uuid)));
        Ok(list)
    }
}

pub fn manage_saved(selected: SavedNetwork, action: SavedAction) -> Result<&'static str> {
    unsafe {
        let context = Context::open();
        let client = client(&context)?;
        let mut matches = saved_profiles(client.0)
            .filter(|&profile| text(nm_connection_get_uuid(profile)) == selected.uuid);
        let stale = "Saved profile changed. Refresh.";
        let profile = matches.next().ok_or(stale)?;
        if matches.next().is_some() || selected.owner != text(nm_client_get_dbus_name_owner(client.0))
            || selected.path != text(nm_object_get_path(profile))
            || selected.version == 0 || selected.version != nm_remote_connection_get_version_id(profile) {
            return Err(stale);
        }

        match action {
            SavedAction::Join => {
                if profile_active(client.0, profile) { return Ok("Profile is already in use"); }
                let (device, ap) = profile_ap(client.0, profile).ok_or("Network is out of range or Wi-Fi is off")?;
                let active = activate(&context, client.0, profile, device, ap)?;
                wait_activated(&context, client.0, &active, true)?;
                Ok("Connected")
            }
            SavedAction::Toggle => set_autojoin(&context, profile, selected.version, !selected.autojoin),
            SavedAction::Forget => {
                // The confirmation warns when this profile is in use. Refuse
                // the operation if that fact changed before the request.
                if profile_active(client.0, profile) != selected.active {
                    return Err("Profile use changed. Refresh.");
                }
                let profile = Object(g_object_ref(profile));
                let reply = context.wait(15, |cancel, done, data| {
                    nm_remote_connection_delete_async(profile.0, cancel, done, data);
                })?;
                let mut error = NIL;
                if nm_remote_connection_delete_finish(profile.0, reply.0, &mut error) == 0 {
                    return Err(error_message(error, "Could not forget saved profile"));
                }
                Ok("Forgot saved profile")
            }
        }
    }
}

unsafe fn set_autojoin(context: &Context, profile: Ptr, version: u64, enabled: bool) -> Result<&'static str> {
    unsafe {
        let target = Object(g_object_ref(profile));
        let copy = Object(nm_simple_connection_new_clone(target.0));
        let setting = nm_connection_get_setting_connection(copy.0);
        g_object_set(setting, c"autoconnect".as_ptr(), c_int::from(enabled), std::ptr::null::<c_char>());
        // Serialize without secrets. Update2 merges existing credentials on the
        // daemon, and the version precondition protects other settings.
        let settings = g_variant_ref_sink(nm_connection_to_dbus(copy.0, 1));
        let args = g_variant_ref_sink(g_variant_new_parsed(c"{'version-id': <%t>}".as_ptr(), version));
        let reply = context.wait(15, |cancel, done, data| {
            // TO_DISK | NO_REAPPLY
            nm_remote_connection_update2(target.0, settings, 0x41, args, cancel, done, data);
        });
        g_variant_unref(settings);
        g_variant_unref(args);
        let mut error = NIL;
        let updated = nm_remote_connection_update2_finish(target.0, reply?.0, &mut error);
        if updated.is_null() { return Err(error_message(error, "Could not change auto-join. Refresh.")); }
        g_variant_unref(updated);
        Ok(if enabled { "Auto-join on" } else { "Auto-join off" })
    }
}
