package com.terapp.linux.ui.screens

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.terapp.linux.bridge.BackendStatusInfo
import com.terapp.linux.bridge.DeviceProbeInfo
import com.terapp.linux.ui.theme.MonoFont
import com.terapp.linux.ui.theme.TerAppColors

@Composable
fun ProbeScreen(
    probe: DeviceProbeInfo?,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(TerAppColors.Background)
            .padding(horizontal = 14.dp, vertical = 12.dp)
    ) {
        Text(
            "Diagnostik Perangkat & Backend",
            color = TerAppColors.TextPrimary,
            fontSize = 18.sp,
            fontWeight = FontWeight.Bold
        )
        Text(
            "Deteksi langsung oleh Rust core engine (terapp-core)",
            color = TerAppColors.TextMuted,
            fontSize = 12.sp
        )
        Spacer(Modifier.height(12.dp))

        if (probe == null) {
            Text("Memuat hasil probe...", color = TerAppColors.TextMuted, fontFamily = MonoFont)
            return@Column
        }

        LazyColumn(
            contentPadding = PaddingValues(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            item {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(TerAppColors.Surface)
                        .border(1.dp, TerAppColors.Border, RoundedCornerShape(10.dp))
                        .padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    Text("Spesifikasi Host", color = TerAppColors.Cyan, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                    KeyVal("Model", probe.deviceModel)
                    KeyVal("Arsitektur", "${probe.arch} (${probe.cpuCores} cores)")
                    KeyVal("Total RAM", "${probe.totalRamMb} MiB")
                    KeyVal("Android SDK", "API ${probe.androidSdk}")
                    KeyVal("KVM Runtime", probe.kvmKernelConfig)
                    KeyVal("Rekomendasi", probe.recommendedBackend)
                    Spacer(Modifier.height(4.dp))
                    Text(probe.hostKernel, color = TerAppColors.TextMuted, fontSize = 10.sp, fontFamily = MonoFont)
                }
            }

            item { BackendCard("AVF (crosvm Rust · Android 15/16+)", probe.avf) }
            item { BackendCard("Custom Pure-Rust KVM VMM (/dev/kvm)", probe.kvm) }
            item { BackendCard("User-Mode Linux ARM64 (libuml_kernel.so)", probe.uml) }
            item { BackendCard("QEMU aarch64 TCG (libqemu_aarch64.so)", probe.qemu) }

            item {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(TerAppColors.Surface)
                        .border(1.dp, TerAppColors.Amber.copy(alpha = 0.45f), RoundedCornerShape(10.dp))
                        .padding(12.dp)
                ) {
                    Text(
                        "Aktifkan Izin AVF via ADB",
                        color = TerAppColors.Amber,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Spacer(Modifier.height(6.dp))
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(6.dp))
                            .background(TerAppColors.Background)
                            .border(1.dp, TerAppColors.Border, RoundedCornerShape(6.dp))
                            .padding(8.dp)
                    ) {
                        Text(probe.adbGrantCmd, color = TerAppColors.Emerald, fontSize = 11.sp, fontFamily = MonoFont)
                    }
                    Spacer(Modifier.height(8.dp))
                    OutlinedButton(
                        onClick = {
                            val mgr = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            mgr.setPrimaryClip(ClipData.newPlainText("adb-avf", probe.adbGrantCmd))
                            Toast.makeText(context, "Perintah ADB disalin", Toast.LENGTH_SHORT).show()
                        },
                        shape = RoundedCornerShape(10.dp)
                    ) {
                        Icon(Icons.Default.ContentCopy, contentDescription = null, modifier = Modifier.size(15.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Salin Perintah ADB", fontSize = 12.sp, maxLines = 1, softWrap = false)
                    }
                }
            }
        }
    }
}

@Composable
private fun KeyVal(k: String, v: String) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.Top
    ) {
        Text(
            k,
            color = TerAppColors.TextMuted,
            fontSize = 12.sp,
            maxLines = 1,
            softWrap = false,
            modifier = Modifier.padding(end = 12.dp)
        )
        Text(
            v,
            color = TerAppColors.TextPrimary,
            fontSize = 12.sp,
            fontFamily = MonoFont,
            fontWeight = FontWeight.Medium,
            textAlign = TextAlign.End,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f)
        )
    }
}

@Composable
private fun BackendCard(title: String, status: BackendStatusInfo) {
    val badgeText: String
    val badgeColor = when {
        status.available && status.permissionGranted -> {
            badgeText = "READY"
            TerAppColors.Emerald
        }
        status.available -> {
            badgeText = "NEED PERM"
            TerAppColors.Amber
        }
        else -> {
            badgeText = "UNAVAIL"
            TerAppColors.Error
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(TerAppColors.Surface)
            .border(1.dp, TerAppColors.Border, RoundedCornerShape(10.dp))
            .padding(12.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                title,
                color = TerAppColors.TextPrimary,
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(8.dp))
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .background(badgeColor.copy(alpha = 0.16f))
                    .border(1.dp, badgeColor.copy(alpha = 0.5f), RoundedCornerShape(4.dp))
                    .padding(horizontal = 6.dp, vertical = 2.dp)
            ) {
                Text(
                    badgeText,
                    color = badgeColor,
                    fontSize = 10.sp,
                    fontFamily = MonoFont,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    softWrap = false
                )
            }
        }
        Spacer(Modifier.height(6.dp))
        Text(status.reason, color = TerAppColors.TextPrimary, fontSize = 12.sp)
        Spacer(Modifier.height(3.dp))
        Text(status.hint, color = TerAppColors.TextMuted, fontSize = 11.sp)
    }
}
