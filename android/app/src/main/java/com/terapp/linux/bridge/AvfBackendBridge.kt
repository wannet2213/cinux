package com.terapp.linux.bridge

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.ParcelFileDescriptor
import android.util.Log
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.util.concurrent.atomic.AtomicBoolean

data class AvfProbeResult(
    val available: Boolean,
    val permissionGranted: Boolean,
    val reason: String
)

/**
 * Reflection bridge for Android Virtualization Framework (AVF / crosvm).
 * Avoids requiring hidden @SystemApi SDK stubs at compile time while cleanly
 * supporting non-protected custom Linux VMs on Android 14/15/16+ devices.
 */
object AvfBackendBridge {
    private const val TAG = "TerApp"
    private const val PERM_MANAGE_VM = "android.permission.MANAGE_VIRTUAL_MACHINE"

    private var activeVm: Any? = null
    private val running = AtomicBoolean(false)

    fun probe(context: Context): AvfProbeResult {
        if (Build.VERSION.SDK_INT < 34) {
            return AvfProbeResult(false, false, "AVF membutuhkan Android 14+ (API 34).")
        }
        val permGranted =
            context.checkSelfPermission(PERM_MANAGE_VM) == PackageManager.PERMISSION_GRANTED
        return try {
            val vmm = context.getSystemService("virtualization")
                ?: return AvfProbeResult(
                    false,
                    permGranted,
                    "Layanan sistem 'virtualization' (AVF) tidak tersedia di ROM/perangkat ini."
                )
            val capsMethod = vmm.javaClass.methods.firstOrNull { it.name == "getCapabilities" }
            val caps = capsMethod?.invoke(vmm) as? Int ?: 0
            val nonProtectedSupported = (caps and 2) != 0
            val protectedSupported = (caps and 1) != 0
            if (nonProtectedSupported) {
                AvfProbeResult(
                    true,
                    permGranted,
                    if (permGranted) {
                        "AVF non-protected VM siap digunakan (crosvm Rust)."
                    } else {
                        "AVF tersedia, tetapi izin MANAGE_VIRTUAL_MACHINE belum diberikan."
                    }
                )
            } else if (protectedSupported) {
                AvfProbeResult(
                    false,
                    permGranted,
                    "Perangkat hanya melaporkan protected VM; non-protected Linux VM belum aktif."
                )
            } else {
                AvfProbeResult(
                    false,
                    permGranted,
                    "VirtualMachineManager aktif tetapi capabilities=0 (hypervisor tidak aktif)."
                )
            }
        } catch (se: SecurityException) {
            AvfProbeResult(
                true,
                false,
                "AVF terdeteksi, butuh izin MANAGE_VIRTUAL_MACHINE via ADB/Shizuku."
            )
        } catch (t: Throwable) {
            AvfProbeResult(false, permGranted, "Gagal memeriksa AVF: ${t.message}")
        }
    }

    fun launchFromSpec(context: Context, specJson: String): Result<String> {
        stop()
        return runCatching {
            val spec = JSONObject(specJson)
            val vmName = spec.getString("vm_name")
            val kernelPath = if (spec.isNull("kernel_path")) "" else spec.optString("kernel_path")
            val diskPath = spec.optString("disk_path")
            val memoryMb = spec.optLong("memory_mb", 1024)
            val vcpus = spec.optInt("vcpus", 2)
            val cmdline = spec.optString("cmdline", "console=ttyS0 root=/dev/vda1 rw")

            if (kernelPath.isEmpty() || !File(kernelPath).exists()) {
                error("Kernel Linux ARM64 (Image) belum diimpor untuk VM AVF ini.")
            }
            if (diskPath.isEmpty() || !File(diskPath).exists()) {
                error("File disk image belum tersedia: $diskPath")
            }

            val vmm = context.getSystemService("virtualization")
                ?: error("VirtualMachineManager tidak tersedia.")

            val cfgBuilderCls = Class.forName("android.system.virtualmachine.VirtualMachineConfig\$Builder")
            val customBuilderCls = Class.forName("android.system.virtualmachine.VirtualMachineCustomImageConfig\$Builder")

            val customBuilder = customBuilderCls.getConstructor().newInstance()
            customBuilderCls.getMethod("setName", String::class.java).invoke(customBuilder, vmName)
            customBuilderCls.getMethod("setKernelPath", String::class.java).invoke(customBuilder, kernelPath)
            customBuilderCls.getMethod("useNetwork", Boolean::class.javaPrimitiveType).invoke(customBuilder, true)
            customBuilderCls.methods
                .firstOrNull { it.name == "addDisk" && it.parameterCount == 2 }
                ?.invoke(customBuilder, diskPath, true)
            customBuilderCls.methods
                .firstOrNull { it.name == "addParam" && it.parameterCount == 1 }
                ?.let { addParam ->
                    cmdline.split(" ").filter { it.isNotBlank() }.forEach { token ->
                        addParam.invoke(customBuilder, token)
                    }
                }
            val customCfg = customBuilderCls.getMethod("build").invoke(customBuilder)

            val cfgBuilder = cfgBuilderCls.getConstructor(Context::class.java).newInstance(context)
            cfgBuilderCls.getMethod("setProtectedVm", Boolean::class.javaPrimitiveType)
                .invoke(cfgBuilder, false)
            cfgBuilderCls.getMethod("setMemoryBytes", Long::class.javaPrimitiveType)
                .invoke(cfgBuilder, memoryMb * 1024L * 1024L)
            cfgBuilderCls.getMethod("setCpuTopology", Int::class.javaPrimitiveType)
                .invoke(cfgBuilder, if (vcpus > 1) 1 else 0)
            cfgBuilderCls.methods
                .firstOrNull { it.name == "setCustomImageConfig" }
                ?.invoke(cfgBuilder, customCfg)
            val vmCfg = cfgBuilderCls.getMethod("build").invoke(cfgBuilder)

            val vm = vmm.javaClass.methods
                .first { it.name == "getOrCreate" && it.parameterCount == 2 }
                .invoke(vmm, vmName, vmCfg)!!
            vm.javaClass.getMethod("run").invoke(vm)
            activeVm = vm
            running.set(true)

            startConsoleBridge(vm)
            "AVF VM '$vmName' berjalan."
        }.onFailure { err ->
            Log.e(TAG, "AVF launch failed", err)
            TerAppNative.nativeAvfPushOutput(
                "\r\n\u001b[1;31m[AVF ERROR]\u001b[0m ${err.message}\r\n".toByteArray()
            )
        }
    }

    private fun startConsoleBridge(vm: Any) {
        val consoleOut = vm.javaClass.methods.firstOrNull { it.name == "getConsoleOutput" }
            ?.invoke(vm) as? ParcelFileDescriptor
        val consoleIn = vm.javaClass.methods.firstOrNull { it.name == "getConsoleInput" }
            ?.invoke(vm) as? ParcelFileDescriptor

        if (consoleOut != null) {
            Thread({
                FileInputStream(consoleOut.fileDescriptor).use { input ->
                    val buf = ByteArray(4096)
                    while (running.get()) {
                        val n = runCatching { input.read(buf) }.getOrDefault(-1)
                        if (n <= 0) break
                        TerAppNative.nativeAvfPushOutput(buf.copyOf(n))
                    }
                }
            }, "terapp-avf-out").start()
        }

        if (consoleIn != null) {
            Thread({
                FileOutputStream(consoleIn.fileDescriptor).use { output ->
                    while (running.get()) {
                        val pending = TerAppNative.nativeAvfPollInput()
                        if (pending != null && pending.isNotEmpty()) {
                            runCatching {
                                output.write(pending)
                                output.flush()
                            }.onFailure { return@Thread }
                        } else {
                            Thread.sleep(16)
                        }
                    }
                }
            }, "terapp-avf-in").start()
        }
    }

    fun stop() {
        running.set(false)
        val vm = activeVm ?: return
        activeVm = null
        runCatching {
            vm.javaClass.getMethod("stop").invoke(vm)
        }.onFailure {
            Log.w(TAG, "AVF stop warning: ${it.message}")
        }
    }
}
