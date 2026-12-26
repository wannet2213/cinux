use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jbyteArray, jint, jlong, jstring};
use jni::JNIEnv;
use std::path::PathBuf;
use std::sync::OnceLock;
use terapp_core::{
    BackendKind, HostKeyPolicy, ProbeInput, RemoteHostProfile, SnippetEntry, SshSecrets,
    TerAppRuntime,
};

static RUNTIME: OnceLock<TerAppRuntime> = OnceLock::new();

fn jstr(env: &mut JNIEnv, s: JString) -> String {
    env.get_string(&s)
        .map(|v| v.into())
        .unwrap_or_default()
}

fn to_jstring(env: &mut JNIEnv, val: &str) -> jstring {
    env.new_string(val)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn err_json(msg: &str) -> String {
    serde_json::json!({ "ok": false, "error": msg }).to_string()
}

fn init_logger() {
    #[cfg(target_os = "android")]
    {
        let _ = android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("terapp_core"),
        );
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeInit(
    mut env: JNIEnv,
    _cls: JClass,
    data_dir: JString,
    native_lib_dir: JString,
    sdk_int: jint,
    device_model: JString,
    avf_available: jboolean,
    avf_perm_granted: jboolean,
    avf_reason: JString,
    bundled_initrd_path: JString,
) -> jstring {
    init_logger();
    let input = ProbeInput {
        native_lib_dir: jstr(&mut env, native_lib_dir),
        sdk_int,
        device_model: jstr(&mut env, device_model),
        avf_available: avf_available != 0,
        avf_perm_granted: avf_perm_granted != 0,
        avf_reason: jstr(&mut env, avf_reason),
    };
    let dir = PathBuf::from(jstr(&mut env, data_dir));
    let initrd_raw = jstr(&mut env, bundled_initrd_path);
    let initrd = if initrd_raw.is_empty() {
        None
    } else {
        Some(initrd_raw)
    };
    let rt = RUNTIME.get_or_init(|| TerAppRuntime::init(dir, input, initrd));
    let out = serde_json::to_string(rt.probe()).unwrap_or_else(|e| err_json(&e.to_string()));
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeProbeJson(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => serde_json::to_string(rt.probe()).unwrap_or_else(|e| err_json(&e.to_string())),
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeDistroCatalogJson(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => {
            serde_json::to_string(&rt.distro_catalog()).unwrap_or_else(|e| err_json(&e.to_string()))
        }
        None => serde_json::to_string(&terapp_core::builtin_distro_catalog())
            .unwrap_or_else(|_| "[]".into()),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeListVmsJson(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => {
            serde_json::to_string(&rt.list_vms()).unwrap_or_else(|e| err_json(&e.to_string()))
        }
        None => "[]".into(),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeCreateVm(
    mut env: JNIEnv,
    _cls: JClass,
    name: JString,
    distro_id: JString,
    backend: JString,
    vcpus: jint,
    memory_mb: jint,
    disk_mb: jint,
    clone_base_image: jboolean,
) -> jstring {
    let name = jstr(&mut env, name);
    let distro_id = jstr(&mut env, distro_id);
    let backend = BackendKind::from_str_lossy(&jstr(&mut env, backend));
    let out = match RUNTIME.get() {
        Some(rt) => match rt.create_vm(
            &name,
            &distro_id,
            backend,
            vcpus.max(1) as u32,
            memory_mb.max(256) as u64,
            disk_mb.max(64) as u64,
            clone_base_image != 0,
        ) {
            Ok(vm) => serde_json::json!({ "ok": true, "vm": vm }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeDeleteVm(
    mut env: JNIEnv,
    _cls: JClass,
    vm_id: JString,
) -> jstring {
    let id = jstr(&mut env, vm_id);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.delete_vm(&id) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeAttachImage(
    mut env: JNIEnv,
    _cls: JClass,
    vm_id: JString,
    disk_path: JString,
    kernel_path: JString,
) -> jstring {
    let id = jstr(&mut env, vm_id);
    let disk = jstr(&mut env, disk_path);
    let kernel = jstr(&mut env, kernel_path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.attach_image(&id, &disk, &kernel) {
            Ok(vm) => serde_json::json!({ "ok": true, "vm": vm }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeStartVm(
    mut env: JNIEnv,
    _cls: JClass,
    vm_id: JString,
    backend_override: JString,
) -> jstring {
    let id = jstr(&mut env, vm_id);
    let ov = BackendKind::from_str_lossy(&jstr(&mut env, backend_override));
    let out = match RUNTIME.get() {
        Some(rt) => {
            let resp = if id == "diag" || ov == BackendKind::DiagnosticShell {
                rt.start_diagnostic_shell()
            } else {
                rt.start_vm(&id, ov)
            };
            serde_json::to_string(&resp).unwrap_or_else(|e| err_json(&e.to_string()))
        }
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeStopVm(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    if let Some(rt) = RUNTIME.get() {
        rt.stop_vm();
        let st = rt.active_state();
        let resp = terapp_core::StartVmResponse {
            ok: true,
            vm_id: st.vm_id.unwrap_or_default(),
            active_backend: st.backend,
            message: "VM dihentikan.".into(),
            avf_launch_spec: None,
        };
        let out = serde_json::to_string(&resp).unwrap_or_else(|e| err_json(&e.to_string()));
        to_jstring(&mut env, &out)
    } else {
        to_jstring(&mut env, &err_json("runtime not initialized"))
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeActiveStateJson(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => {
            serde_json::to_string(&rt.active_state()).unwrap_or_else(|e| err_json(&e.to_string()))
        }
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeWriteInput(
    env: JNIEnv,
    _cls: JClass,
    bytes: JByteArray,
) {
    if let (Some(rt), Ok(buf)) = (RUNTIME.get(), env.convert_byte_array(bytes)) {
        rt.write_input(&buf);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeResizeTerminal(
    _env: JNIEnv,
    _cls: JClass,
    cols: jint,
    rows: jint,
) {
    if let Some(rt) = RUNTIME.get() {
        rt.resize_terminal(cols.max(1) as usize, rows.max(1) as usize);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeScrollViewport(
    _env: JNIEnv,
    _cls: JClass,
    delta_lines: jint,
) {
    if let Some(rt) = RUNTIME.get() {
        rt.scroll_viewport(delta_lines as isize);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativePollSnapshot(
    env: JNIEnv,
    _cls: JClass,
    last_revision: jlong,
) -> jbyteArray {
    let Some(rt) = RUNTIME.get() else {
        return std::ptr::null_mut();
    };
    let Some(bytes) = rt.poll_snapshot(last_revision as u64) else {
        return std::ptr::null_mut();
    };
    env.byte_array_from_slice(&bytes)
        .map(|a| a.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeWaitForUpdate(
    _env: JNIEnv,
    _cls: JClass,
    last_revision: jlong,
    timeout_ms: jint,
) -> jboolean {
    let Some(rt) = RUNTIME.get() else {
        return 0;
    };
    u8::from(rt.wait_for_update(last_revision as u64, timeout_ms.max(1) as u64))
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeWakeWaiter(
    _env: JNIEnv,
    _cls: JClass,
) {
    if let Some(rt) = RUNTIME.get() {
        rt.wake_waiter();
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeAvfPushOutput(
    env: JNIEnv,
    _cls: JClass,
    bytes: JByteArray,
) {
    if let (Some(rt), Ok(buf)) = (RUNTIME.get(), env.convert_byte_array(bytes)) {
        rt.avf_push_output(&buf);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeAvfPollInput(
    env: JNIEnv,
    _cls: JClass,
) -> jbyteArray {
    let Some(rt) = RUNTIME.get() else {
        return std::ptr::null_mut();
    };
    let Some(bytes) = rt.avf_poll_input() else {
        return std::ptr::null_mut();
    };
    env.byte_array_from_slice(&bytes)
        .map(|a| a.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeExtractBaseGzip(
    mut env: JNIEnv,
    _cls: JClass,
    distro_id: JString,
    gz_path: JString,
) -> jstring {
    let distro = jstr(&mut env, distro_id);
    let gz = jstr(&mut env, gz_path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.extract_base_gzip(&distro, &gz) {
            Ok(base) => serde_json::json!({ "ok": true, "base": base }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeVisibleText(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => rt.visible_text(),
        None => String::new(),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativePollClipboardEvent(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let Some(rt) = RUNTIME.get() else {
        return std::ptr::null_mut();
    };
    let Some(ev) = rt.poll_clipboard_event() else {
        return std::ptr::null_mut();
    };
    let json = match ev {
        terapp_core::ClipboardEvent::Write { selection, text } => serde_json::json!({
            "op": "write",
            "selection": selection,
            "text": text,
        }),
        terapp_core::ClipboardEvent::ReadRequest { selection } => serde_json::json!({
            "op": "read",
            "selection": selection,
            "text": "",
        }),
    }
    .to_string();
    to_jstring(&mut env, &json)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeRespondClipboardRead(
    mut env: JNIEnv,
    _cls: JClass,
    selection: JString,
    text: JString,
) {
    let sel = jstr(&mut env, selection);
    let txt = jstr(&mut env, text);
    if let Some(rt) = RUNTIME.get() {
        rt.respond_clipboard_read(&sel, &txt);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeExtractText(
    mut env: JNIEnv,
    _cls: JClass,
    start_row: jint,
    start_col: jint,
    end_row: jint,
    end_col: jint,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => rt.extract_viewport_text(
            start_row.max(0) as usize,
            start_col.max(0) as usize,
            end_row.max(0) as usize,
            end_col.max(0) as usize,
        ),
        None => String::new(),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSetVmNetworking(
    mut env: JNIEnv,
    _cls: JClass,
    vm_id: JString,
    enabled: jboolean,
) -> jstring {
    let id = jstr(&mut env, vm_id);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.set_vm_networking(&id, enabled != 0) {
            Ok(vm) => serde_json::json!({ "ok": true, "vm": vm }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSetVmPortForwards(
    mut env: JNIEnv,
    _cls: JClass,
    vm_id: JString,
    port_forwards: JString,
    lan_expose: jboolean,
) -> jstring {
    let id = jstr(&mut env, vm_id);
    let ports = jstr(&mut env, port_forwards);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.set_vm_port_forwards(&id, &ports, lan_expose != 0) {
            Ok(vm) => serde_json::json!({ "ok": true, "vm": vm }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeUpdateVmSettings(
    mut env: JNIEnv,
    _cls: JClass,
    vm_id: JString,
    settings_json: JString,
) -> jstring {
    let id = jstr(&mut env, vm_id);
    let raw = jstr(&mut env, settings_json);
    let out = match RUNTIME.get() {
        Some(rt) => match serde_json::from_str::<terapp_core::VmSettingsUpdate>(&raw) {
            Ok(update) => match rt.update_vm_settings(&id, update) {
                Ok(vm) => serde_json::json!({ "ok": true, "vm": vm }).to_string(),
                Err(e) => err_json(&e),
            },
            Err(e) => err_json(&format!("Format pengaturan tidak valid: {e}")),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeResizeVmDisk(
    mut env: JNIEnv,
    _cls: JClass,
    vm_id: JString,
    new_size_mb: jint,
) -> jstring {
    let id = jstr(&mut env, vm_id);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.resize_vm_disk(&id, new_size_mb.max(16) as u64) {
            Ok(vm) => serde_json::json!({ "ok": true, "vm": vm }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeRegisterBaseImage(
    mut env: JNIEnv,
    _cls: JClass,
    distro_id: JString,
    file_path: JString,
) -> jstring {
    let distro = jstr(&mut env, distro_id);
    let path = jstr(&mut env, file_path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.register_base_image(&distro, &path) {
            Ok(base) => serde_json::json!({ "ok": true, "base": base }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeImportCustomBase(
    mut env: JNIEnv,
    _cls: JClass,
    name: JString,
    file_path: JString,
) -> jstring {
    let base_name = jstr(&mut env, name);
    let path = jstr(&mut env, file_path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.import_custom_base(&base_name, &path) {
            Ok(base) => serde_json::json!({ "ok": true, "base": base }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeDeleteBaseImage(
    mut env: JNIEnv,
    _cls: JClass,
    base_id: JString,
) -> jstring {
    let id = jstr(&mut env, base_id);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.delete_base_image(&id) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSetSharedStorageDir(
    mut env: JNIEnv,
    _cls: JClass,
    path: JString,
) {
    let raw = jstr(&mut env, path);
    if let Some(rt) = RUNTIME.get() {
        let dir = if raw.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(raw.trim()))
        };
        rt.set_shared_storage_dir(dir);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeNotifyNetworkChanged(
    _env: JNIEnv,
    _cls: JClass,
) {
    if let Some(rt) = RUNTIME.get() {
        rt.notify_network_changed();
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeListLocalSessionsJson(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => serde_json::to_string(&rt.list_local_sessions())
            .unwrap_or_else(|_| "[]".into()),
        None => "[]".into(),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeNewLocalSession(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => match rt.new_local_session() {
            Ok(session) => serde_json::json!({ "ok": true, "session": session }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSelectLocalSession(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: jint,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => match rt.select_local_session(session_id.max(0) as u32) {
            Ok(session) => serde_json::json!({ "ok": true, "session": session }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeCloseLocalSession(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: jint,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => match rt.close_local_session(session_id.max(0) as u32) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeListTerminalTabsJson(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => serde_json::to_string(&rt.list_terminal_tabs())
            .unwrap_or_else(|_| "[]".into()),
        None => "[]".into(),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSelectTerminalTab(
    mut env: JNIEnv,
    _cls: JClass,
    tab_key: JString,
) -> jstring {
    let key = jstr(&mut env, tab_key);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.select_terminal_tab(&key) {
            Ok(tab) => serde_json::json!({ "ok": true, "tab": tab }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeStopVmById(
    mut env: JNIEnv,
    _cls: JClass,
    vm_id: JString,
) -> jstring {
    let id = jstr(&mut env, vm_id);
    let out = match RUNTIME.get() {
        Some(rt) => {
            let stopped = rt.stop_vm_by_id(&id);
            serde_json::json!({ "ok": stopped }).to_string()
        }
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeStopAllVms(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => {
            rt.stop_all_vms();
            serde_json::json!({ "ok": true }).to_string()
        }
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSendBytesToTab(
    mut env: JNIEnv,
    _cls: JClass,
    tab_key: JString,
    bytes: JByteArray,
) -> jstring {
    let key = jstr(&mut env, tab_key);
    let buf = env.convert_byte_array(bytes).unwrap_or_default();
    let out = match RUNTIME.get() {
        Some(rt) => match rt.send_bytes_to_tab(&key, &buf) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

// --- Remote Hosts ---

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeListRemoteHostsJson(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => serde_json::to_string(&rt.list_remote_hosts()).unwrap_or_else(|_| "[]".into()),
        None => "[]".into(),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSaveRemoteHost(
    mut env: JNIEnv,
    _cls: JClass,
    host_json: JString,
) -> jstring {
    let raw = jstr(&mut env, host_json);
    let out = match RUNTIME.get() {
        Some(rt) => match serde_json::from_str::<RemoteHostProfile>(&raw) {
            Ok(profile) => match rt.save_remote_host(profile) {
                Ok(saved) => serde_json::json!({ "ok": true, "host": saved }).to_string(),
                Err(e) => err_json(&e),
            },
            Err(e) => err_json(&format!("Format data host tidak valid: {e}")),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeDeleteRemoteHost(
    mut env: JNIEnv,
    _cls: JClass,
    host_id: JString,
) -> jstring {
    let id = jstr(&mut env, host_id);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.delete_remote_host(&id) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

// --- SSH Keys ---

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeListSshKeysJson(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => serde_json::to_string(&rt.list_ssh_keys()).unwrap_or_else(|_| "[]".into()),
        None => "[]".into(),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeGenerateSshKey(
    mut env: JNIEnv,
    _cls: JClass,
    name: JString,
    algorithm: JString,
    passphrase: JString,
) -> jstring {
    let name = jstr(&mut env, name);
    let alg = jstr(&mut env, algorithm);
    let pass = jstr(&mut env, passphrase);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.generate_ssh_key(&name, &alg, &pass) {
            Ok((meta, pem)) => {
                serde_json::json!({ "ok": true, "key": meta, "private_key_pem": pem.as_str() })
                    .to_string()
            }
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeImportSshKey(
    mut env: JNIEnv,
    _cls: JClass,
    name: JString,
    private_key_pem: JString,
    passphrase: JString,
) -> jstring {
    let name = jstr(&mut env, name);
    let pem = jstr(&mut env, private_key_pem);
    let pass = jstr(&mut env, passphrase);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.import_ssh_key(&name, &pem, &pass) {
            Ok((meta, norm_pem)) => {
                serde_json::json!({ "ok": true, "key": meta, "private_key_pem": norm_pem.as_str() })
                    .to_string()
            }
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeDeleteSshKey(
    mut env: JNIEnv,
    _cls: JClass,
    key_id: JString,
) -> jstring {
    let id = jstr(&mut env, key_id);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.delete_ssh_key(&id) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeDeploySshPublicKey(
    mut env: JNIEnv,
    _cls: JClass,
    host_id: JString,
    password: JString,
    private_key_pem: JString,
    passphrase: JString,
    host_key_policy: JString,
    public_key_line: JString,
) -> jstring {
    let hid = jstr(&mut env, host_id);
    let pw = jstr(&mut env, password);
    let pem = jstr(&mut env, private_key_pem);
    let pass = jstr(&mut env, passphrase);
    let policy = HostKeyPolicy::from_str_lossy(&jstr(&mut env, host_key_policy));
    let pubkey = jstr(&mut env, public_key_line);
    let secrets = SshSecrets::from_raw(&pw, &pem, &pass);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.deploy_ssh_public_key(&hid, &secrets, policy, &pubkey) {
            Ok(msg) => serde_json::json!({ "ok": true, "message": msg }).to_string(),
            Err(e) => TerAppRuntime::ssh_connect_err_json(e).to_string(),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

// --- Known Hosts ---

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeListKnownHostsJson(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => serde_json::to_string(&rt.list_known_hosts()).unwrap_or_else(|_| "[]".into()),
        None => "[]".into(),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeTrustKnownHost(
    mut env: JNIEnv,
    _cls: JClass,
    host_port: JString,
    algorithm: JString,
    fingerprint: JString,
) -> jstring {
    let hp = jstr(&mut env, host_port);
    let alg = jstr(&mut env, algorithm);
    let fp = jstr(&mut env, fingerprint);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.trust_known_host(&hp, &alg, &fp) {
            Ok(entry) => serde_json::json!({ "ok": true, "entry": entry }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeDeleteKnownHost(
    mut env: JNIEnv,
    _cls: JClass,
    host_port: JString,
) -> jstring {
    let hp = jstr(&mut env, host_port);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.delete_known_host(&hp) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

// --- Snippets ---

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeListSnippetsJson(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => serde_json::to_string(&rt.list_snippets()).unwrap_or_else(|_| "[]".into()),
        None => "[]".into(),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSaveSnippet(
    mut env: JNIEnv,
    _cls: JClass,
    snippet_json: JString,
) -> jstring {
    let raw = jstr(&mut env, snippet_json);
    let out = match RUNTIME.get() {
        Some(rt) => match serde_json::from_str::<SnippetEntry>(&raw) {
            Ok(entry) => match rt.save_snippet(entry) {
                Ok(saved) => serde_json::json!({ "ok": true, "snippet": saved }).to_string(),
                Err(e) => err_json(&e),
            },
            Err(e) => err_json(&format!("Format snippet tidak valid: {e}")),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeDeleteSnippet(
    mut env: JNIEnv,
    _cls: JClass,
    snippet_id: JString,
) -> jstring {
    let id = jstr(&mut env, snippet_id);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.delete_snippet(&id) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

// --- Remote SSH Sessions ---

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeConnectRemoteHost(
    mut env: JNIEnv,
    _cls: JClass,
    host_id: JString,
    password: JString,
    private_key_pem: JString,
    passphrase: JString,
    host_key_policy: JString,
) -> jstring {
    let hid = jstr(&mut env, host_id);
    let pw = jstr(&mut env, password);
    let pem = jstr(&mut env, private_key_pem);
    let pass = jstr(&mut env, passphrase);
    let policy = HostKeyPolicy::from_str_lossy(&jstr(&mut env, host_key_policy));
    let secrets = SshSecrets::from_raw(&pw, &pem, &pass);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.connect_remote_host(&hid, &secrets, policy) {
            Ok(tab) => serde_json::json!({ "ok": true, "tab": tab }).to_string(),
            Err(e) => TerAppRuntime::ssh_connect_err_json(e).to_string(),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeDisconnectRemoteSession(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let out = match RUNTIME.get() {
        Some(rt) => {
            let ok = rt.disconnect_remote_session(&sid);
            serde_json::json!({ "ok": ok }).to_string()
        }
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeDisconnectAllRemoteSessions(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let out = match RUNTIME.get() {
        Some(rt) => {
            rt.disconnect_all_remote_sessions();
            serde_json::json!({ "ok": true }).to_string()
        }
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

// --- SFTP ---

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpConnect(
    mut env: JNIEnv,
    _cls: JClass,
    host_id: JString,
    password: JString,
    private_key_pem: JString,
    passphrase: JString,
    host_key_policy: JString,
) -> jstring {
    let hid = jstr(&mut env, host_id);
    let pw = jstr(&mut env, password);
    let pem = jstr(&mut env, private_key_pem);
    let pass = jstr(&mut env, passphrase);
    let policy = HostKeyPolicy::from_str_lossy(&jstr(&mut env, host_key_policy));
    let secrets = SshSecrets::from_raw(&pw, &pem, &pass);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_connect(&hid, &secrets, policy) {
            Ok((session_id, cwd)) => {
                serde_json::json!({ "ok": true, "session_id": session_id, "host_id": hid, "cwd": cwd })
                    .to_string()
            }
            Err(e) => TerAppRuntime::ssh_connect_err_json(e).to_string(),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpDisconnect(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let out = match RUNTIME.get() {
        Some(rt) => {
            rt.sftp_disconnect(&sid);
            serde_json::json!({ "ok": true }).to_string()
        }
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpListDir(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
    path: JString,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let p = jstr(&mut env, path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_list_dir(&sid, &p) {
            Ok((cwd, entries)) => {
                serde_json::json!({ "ok": true, "cwd": cwd, "entries": entries }).to_string()
            }
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpMkdir(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
    path: JString,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let p = jstr(&mut env, path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_mkdir(&sid, &p) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpRename(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
    old_path: JString,
    new_path: JString,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let old_p = jstr(&mut env, old_path);
    let new_p = jstr(&mut env, new_path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_rename(&sid, &old_p, &new_p) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpDelete(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
    path: JString,
    is_dir: jboolean,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let p = jstr(&mut env, path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_delete(&sid, &p, is_dir != 0) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpChmod(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
    path: JString,
    mode: jint,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let p = jstr(&mut env, path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_chmod(&sid, &p, mode.max(0) as u32) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpReadText(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
    path: JString,
    max_bytes: jint,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let p = jstr(&mut env, path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_read_text(&sid, &p, max_bytes.max(1024) as usize) {
            Ok(content) => serde_json::json!({ "ok": true, "content": content }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpWriteText(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
    path: JString,
    content: JString,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let p = jstr(&mut env, path);
    let body = jstr(&mut env, content);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_write_text(&sid, &p, &body) {
            Ok(()) => serde_json::json!({ "ok": true }).to_string(),
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpStartUpload(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
    local_path: JString,
    remote_path: JString,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let lp = jstr(&mut env, local_path);
    let rp = jstr(&mut env, remote_path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_start_upload(&sid, &lp, &rp) {
            Ok(transfer_id) => {
                serde_json::json!({ "ok": true, "transfer_id": transfer_id }).to_string()
            }
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpStartDownload(
    mut env: JNIEnv,
    _cls: JClass,
    session_id: JString,
    remote_path: JString,
    local_path: JString,
) -> jstring {
    let sid = jstr(&mut env, session_id);
    let rp = jstr(&mut env, remote_path);
    let lp = jstr(&mut env, local_path);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_start_download(&sid, &rp, &lp) {
            Ok(transfer_id) => {
                serde_json::json!({ "ok": true, "transfer_id": transfer_id }).to_string()
            }
            Err(e) => err_json(&e),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpTransferStatus(
    mut env: JNIEnv,
    _cls: JClass,
    transfer_id: JString,
) -> jstring {
    let tid = jstr(&mut env, transfer_id);
    let out = match RUNTIME.get() {
        Some(rt) => match rt.sftp_transfer_status(&tid) {
            Some(tx) => serde_json::json!({ "ok": true, "transfer": tx }).to_string(),
            None => err_json("Transfer tidak ditemukan."),
        },
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_com_cinux_linux_bridge_TerAppNative_nativeSftpCancelTransfer(
    mut env: JNIEnv,
    _cls: JClass,
    transfer_id: JString,
) -> jstring {
    let tid = jstr(&mut env, transfer_id);
    let out = match RUNTIME.get() {
        Some(rt) => {
            let ok = rt.sftp_cancel_transfer(&tid);
            serde_json::json!({ "ok": ok }).to_string()
        }
        None => err_json("runtime not initialized"),
    };
    to_jstring(&mut env, &out)
}
