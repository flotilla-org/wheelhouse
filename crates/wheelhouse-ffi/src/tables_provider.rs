//! Flotilla's Content Provider (wheelhouse-tables' `Provider`): the
//! Dashboard's entities read from the local flotillad's described tables.
//! The host gives each patch to its cores as it gives a subscription's.
use super::*;
use std::ffi::c_void;
use wheelhouse_tables::Provider;

/// A host's patch callback: one MetadataPatch as JSON, for `context`.
/// Returns what the host's ingress apply returns.
pub type WheelhouseTablesProviderApply = Option<unsafe extern "C" fn(context: *mut c_void, json: *const u8, len: usize) -> u32>;

/// The provider and its connection.
pub struct WheelhouseTablesProvider {
    provider: Provider,
}

/// Starts the provider on the local flotillad, its socket found as
/// Flotilla's clients find it (FLOTILLA_DAEMON_SOCKET, else under its
/// config directory). It calls wake (if not NULL) from another thread
/// whenever something comes. Returns NULL where there is no Unix socket to
/// reach, or no home to find it in. Free it with
/// wheelhouse_tables_provider_stop.
#[no_mangle]
pub extern "C" fn wheelhouse_tables_provider_start(wake: Option<extern "C" fn()>) -> *mut WheelhouseTablesProvider {
    if !cfg!(unix) {
        return ptr::null_mut();
    }
    let Some(socket) = wheelhouse_tables::local_daemon_socket(|name| std::env::var_os(name)) else {
        return ptr::null_mut();
    };
    let endpoint = binnacle_described_http::Endpoint::Unix(socket);
    match Provider::start(endpoint, Box::new(move || wake.map_or((), |wake| wake()))) {
        Ok(provider) => Box::into_raw(Box::new(WheelhouseTablesProvider { provider })),
        Err(_) => ptr::null_mut(),
    }
}

/// Takes what came since the last poll and gives `apply` each patch that
/// brings a core up to date with it, in order. Returns how many `apply` accepted (returned 1).
///
/// # Safety
/// `provider` is NULL or a live handle; `apply` and `context` stay valid
/// for the call.
#[cfg(feature = "json")]
#[no_mangle]
pub unsafe extern "C" fn wheelhouse_tables_provider_poll(
    provider: *mut WheelhouseTablesProvider,
    apply: WheelhouseTablesProviderApply,
    context: *mut c_void,
) -> usize {
    // SAFETY: the caller's contract.
    let Some(provider) = (unsafe { provider.as_mut() }) else {
        return 0;
    };
    let patches = provider.provider.poll();
    // SAFETY: the caller's contract.
    unsafe { give(&patches, apply, context) }
}

/// Gives `apply` everything the provider has given so far, as patches,
/// for a core that has none of it: a new window's, or one whose
/// subscription's facts were just retracted. Returns how many `apply` accepted (returned 1).
///
/// # Safety
/// As wheelhouse_tables_provider_poll.
#[cfg(feature = "json")]
#[no_mangle]
pub unsafe extern "C" fn wheelhouse_tables_provider_snapshot(
    provider: *const WheelhouseTablesProvider,
    apply: WheelhouseTablesProviderApply,
    context: *mut c_void,
) -> usize {
    // SAFETY: the caller's contract.
    let Some(provider) = (unsafe { provider.as_ref() }) else {
        return 0;
    };
    // SAFETY: the caller's contract.
    unsafe { give(&provider.provider.snapshot(), apply, context) }
}

#[cfg(feature = "json")]
unsafe fn give(patches: &[MetadataPatch], apply: WheelhouseTablesProviderApply, context: *mut c_void) -> usize {
    let Some(apply) = apply else {
        return 0;
    };
    let mut accepted = 0;
    for patch in patches {
        let json = match serde_json::to_vec(patch) {
            Ok(json) => json,
            Err(error) => {
                eprintln!("tables provider: a patch for {:?} isn't JSON ({error}); the core misses it", patch.target);
                continue;
            }
        };
        // SAFETY: the caller's contract.
        if unsafe { apply(context, json.as_ptr(), json.len()) } == 1 {
            accepted += 1;
        }
    }
    accepted
}

/// 1 once the listing has come and every table's watch is open, else 0
/// (wheelhouse-tables' `Provider::connected`).
///
/// # Safety
/// `provider` is NULL or a live handle.
#[no_mangle]
pub unsafe extern "C" fn wheelhouse_tables_provider_connected(provider: *const WheelhouseTablesProvider) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { provider.as_ref() }.is_some_and(|p| p.provider.connected()) as u32
}

/// 1 if the server refused one of the listed tables, whose watch isn't
/// opened again until the provider starts again, else 0
/// (wheelhouse-tables' `Provider::refused`).
///
/// # Safety
/// `provider` is NULL or a live handle.
#[no_mangle]
pub unsafe extern "C" fn wheelhouse_tables_provider_refused(provider: *const WheelhouseTablesProvider) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { provider.as_ref() }.is_some_and(|p| p.provider.refused()) as u32
}

/// Stops the provider and frees it.
///
/// # Safety
/// `provider` is NULL or a live handle, never used again.
#[no_mangle]
pub unsafe extern "C" fn wheelhouse_tables_provider_stop(provider: *mut WheelhouseTablesProvider) {
    if !provider.is_null() {
        // SAFETY: the caller's contract.
        drop(unsafe { Box::from_raw(provider) });
    }
}

/// Apply one MetadataPatch, as JSON, that `flotilla pm connect` sent
/// subscription `provider`, as far as flotillad's tables don't describe
/// it (wheelhouse-tables' remainder.rs); a patch they describe entirely
/// is accepted and changes nothing. Otherwise as wheelhouse_apply_patch_json.
///
/// # Safety
/// As wheelhouse_apply_patch_json.
#[cfg(feature = "json")]
#[no_mangle]
pub unsafe extern "C" fn wheelhouse_apply_pm_connect_patch_json(
    h: *mut WheelhouseCore,
    now_ms: u64,
    provider: Text,
    json: Text,
    error_out: *mut *mut c_char,
) -> u32 {
    // SAFETY: the caller's contract.
    unsafe {
        run(h, error_out, |h| {
            let patch: MetadataPatch = serde_json::from_str(&json.read()?).map_err(|e| e.to_string())?;
            h.sidebar.apply(now_ms, &provider.read()?, wheelhouse_tables::pm_connect_remainder(patch))
        })
    }
    .is_some() as u32
}
