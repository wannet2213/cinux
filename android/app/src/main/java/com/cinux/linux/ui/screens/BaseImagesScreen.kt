package com.cinux.linux.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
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
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.OpenInBrowser
import androidx.compose.material.icons.filled.UploadFile
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cinux.linux.bridge.DistroEntry
import com.cinux.linux.ui.theme.MonoFont
import com.cinux.linux.ui.theme.TerAppColors

private data class ExternalBaseSource(
    val name: String,
    val family: String,
    val url: String,
    val hint: String
)

private val EXTERNAL_BASE_SOURCES = listOf(
    ExternalBaseSource(
        name = "Armbian UEFI ARM64 (Bookworm / Trixie / Ubuntu)",
        family = "Armbian · .img.xz",
        url = "https://armbian.com/uefi-arm64",
        hint = "Unduh varian Minimal / CLI (.img.xz), lalu ketuk Impor (ekstrak .xz & deteksi partisi otomatis)."
    ),
    ExternalBaseSource(
        name = "Armbian OS Releases (GitHub Mirror)",
        family = "Armbian · Mirror",
        url = "https://github.com/armbian/os/releases",
        hint = "Mirror rilis resmi Armbian uefi-arm64 (.img.xz) jika situs utama lambat."
    ),
    ExternalBaseSource(
        name = "Alpine Linux Cloud Images (ARM64 RAW)",
        family = "Alpine · .raw/.gz/.xz",
        url = "https://alpinelinux.org/cloud/",
        hint = "Alpine 3.25 OpenRC Disk sudah dibundel bawaan. Image Alpine RAW hasil impor juga mendukung Mode Init OpenRC (rc-service)."
    ),
    ExternalBaseSource(
        name = "Debian Official Cloud Images (Semua Rilis)",
        family = "Debian · .raw",
        url = "https://cloud.debian.org/images/cloud/",
        hint = "Portal lengkap seluruh rilis Debian ARM64 (pilih file nocloud-arm64.raw)."
    )
)

@Composable
fun BaseImagesScreen(
    catalog: List<DistroEntry>,
    downloadState: DownloadProgressState,
    onCreateVmFromBase: (DistroEntry) -> Unit,
    onDownloadBase: (DistroEntry) -> Unit,
    onImportBase: () -> Unit,
    onOpenExternalUrl: (String) -> Unit,
    onDeleteBase: (DistroEntry) -> Unit,
    modifier: Modifier = Modifier
) {
    val readyBases = remember(catalog) { catalog.filter { it.downloaded } }
    val downloadableBases = remember(catalog) { catalog.filter { !it.downloaded && it.downloadUrl != null } }
    var deleteBaseTarget by remember { mutableStateOf<DistroEntry?>(null) }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(TerAppColors.Background)
            .padding(horizontal = 16.dp, vertical = 12.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    "Base Image ARM64",
                    color = TerAppColors.TextPrimary,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    "Template mandiri — hapus base tidak menghapus VM",
                    color = TerAppColors.TextMuted,
                    fontSize = 12.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
            }
            Spacer(Modifier.width(12.dp))
            Button(
                onClick = onImportBase,
                enabled = downloadState.activeLabel == null,
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 10.dp),
                colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Cyan)
            ) {
                Icon(Icons.Default.UploadFile, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(4.dp))
                Text("Impor", fontWeight = FontWeight.SemiBold, maxLines = 1, softWrap = false)
            }
        }

        if (downloadState.activeLabel != null || downloadState.statusMessage != null) {
            Spacer(Modifier.height(10.dp))
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(TerAppColors.Surface)
                    .border(1.dp, TerAppColors.Cyan.copy(alpha = 0.4f), RoundedCornerShape(10.dp))
                    .padding(12.dp)
            ) {
                val label = downloadState.activeLabel ?: downloadState.statusMessage.orEmpty()
                Text(label, color = TerAppColors.TextPrimary, fontSize = 12.sp, fontFamily = MonoFont)
                if (downloadState.activeLabel != null && downloadState.totalBytes > 0) {
                    Spacer(Modifier.height(6.dp))
                    val pct = (downloadState.downloadedBytes.toFloat() / downloadState.totalBytes.toFloat()).coerceIn(0f, 1f)
                    LinearProgressIndicator(progress = { pct }, modifier = Modifier.fillMaxWidth(), color = TerAppColors.Emerald)
                    Spacer(Modifier.height(4.dp))
                    Text(
                        "${formatBytes(downloadState.downloadedBytes)} / ${formatBytes(downloadState.totalBytes)}",
                        color = TerAppColors.TextMuted,
                        fontSize = 11.sp,
                        fontFamily = MonoFont
                    )
                }
            }
        }

        Spacer(Modifier.height(12.dp))

        LazyColumn(
            modifier = Modifier.weight(1f),
            contentPadding = PaddingValues(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            item(key = "ready-header") {
                Text(
                    "Base Siap Pakai (${readyBases.size})",
                    color = TerAppColors.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold
                )
            }

            items(readyBases, key = { "ready:${it.id}" }) { entry ->
                ReadyBaseCard(
                    entry = entry,
                    onCreateVm = { onCreateVmFromBase(entry) },
                    onDelete = { deleteBaseTarget = entry }
                )
            }

            item(key = "download-header") {
                Spacer(Modifier.height(6.dp))
                Text(
                    "Katalog Unduhan Resmi ARM64",
                    color = TerAppColors.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold
                )
            }

            if (downloadableBases.isEmpty()) {
                item(key = "download-empty") {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(TerAppColors.Surface)
                            .border(1.dp, TerAppColors.Border, RoundedCornerShape(12.dp))
                            .padding(14.dp)
                    ) {
                        Text(
                            "Semua base resmi sudah terunduh. Gunakan tombol Impor di atas untuk menambahkan image Armbian atau custom ARM64.",
                            color = TerAppColors.TextMuted,
                            fontSize = 12.sp,
                            lineHeight = 17.sp
                        )
                    }
                }
            } else {
                items(downloadableBases, key = { "dl:${it.id}" }) { entry ->
                    DownloadableBaseCard(
                        entry = entry,
                        isDownloading = downloadState.activeLabel != null,
                        onDownload = { onDownloadBase(entry) }
                    )
                }
            }

            item(key = "external-header") {
                Spacer(Modifier.height(6.dp))
                Text(
                    "Sumber Unduhan Eksternal (Browser → Impor)",
                    color = TerAppColors.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold
                )
            }

            items(EXTERNAL_BASE_SOURCES, key = { "ext:${it.url}" }) { src ->
                ExternalSourceCard(
                    source = src,
                    isBusy = downloadState.activeLabel != null,
                    onOpenSite = { onOpenExternalUrl(src.url) },
                    onImport = onImportBase
                )
            }
        }
    }

    deleteBaseTarget?.let { target ->
        val sizeText = if (target.allocatedBytes > 0) {
            formatBytes(target.allocatedBytes)
        } else {
            formatBytes(target.sizeBytes)
        }
        AlertDialog(
            onDismissRequest = { deleteBaseTarget = null },
            containerColor = TerAppColors.Surface,
            titleContentColor = TerAppColors.TextPrimary,
            textContentColor = TerAppColors.TextMuted,
            title = { Text("Hapus Base Image?", fontWeight = FontWeight.Bold) },
            text = {
                Text(
                    "Yakin ingin menghapus base \"${target.name}\"?\n\n" +
                        "Ruang yang dibebaskan: sekitar $sizeText.\n" +
                        "VM yang sudah dibuat dari base ini tidak ikut terhapus dan tetap dapat dijalankan.",
                    fontSize = 13.sp,
                    lineHeight = 19.sp
                )
            },
            dismissButton = {
                TextButton(onClick = { deleteBaseTarget = null }) {
                    Text("Batal", maxLines = 1, softWrap = false)
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        deleteBaseTarget = null
                        onDeleteBase(target)
                    },
                    shape = RoundedCornerShape(10.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = TerAppColors.Error)
                ) {
                    Text(
                        "Hapus",
                        color = TerAppColors.Background,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        softWrap = false
                    )
                }
            }
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ReadyBaseCard(
    entry: DistroEntry,
    onCreateVm: () -> Unit,
    onDelete: () -> Unit
) {
    val badgeLabel = when {
        entry.builtin -> "Bawaan"
        entry.custom -> "Custom"
        else -> "Tersedia"
    }
    val badgeColor = if (entry.custom) TerAppColors.Cyan else TerAppColors.Emerald
    val sizeInfo = buildString {
        if (entry.diskFormat.isNotBlank()) append(entry.diskFormat)
        if (entry.allocatedBytes > 0 || entry.sizeBytes > 0) {
            if (isNotEmpty()) append(" · ")
            val alloc = formatBytes(if (entry.allocatedBytes > 0) entry.allocatedBytes else entry.sizeBytes)
            if (entry.sizeBytes > 0 && entry.allocatedBytes > 0 && entry.allocatedBytes < entry.sizeBytes * 9 / 10) {
                append("$alloc (virtual ${formatBytes(entry.sizeBytes)})")
            } else {
                append(alloc)
            }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(TerAppColors.Surface)
            .border(1.dp, badgeColor.copy(alpha = 0.45f), RoundedCornerShape(12.dp))
            .padding(14.dp)
    ) {
        Text(
            entry.name,
            color = TerAppColors.TextPrimary,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis
        )
        Spacer(Modifier.height(4.dp))
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            Text(
                "${entry.family} · ${entry.arch}",
                color = TerAppColors.Cyan,
                fontSize = 11.sp,
                fontFamily = MonoFont,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .background(badgeColor.copy(alpha = 0.16f))
                    .border(1.dp, badgeColor.copy(alpha = 0.5f), RoundedCornerShape(4.dp))
                    .padding(horizontal = 6.dp, vertical = 1.dp)
            ) {
                Text(
                    badgeLabel,
                    color = badgeColor,
                    fontSize = 10.sp,
                    fontFamily = MonoFont,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    softWrap = false
                )
            }
        }
        if (sizeInfo.isNotEmpty()) {
            Spacer(Modifier.height(4.dp))
            Text(sizeInfo, color = TerAppColors.TextMuted, fontSize = 11.sp, fontFamily = MonoFont)
        }
        Spacer(Modifier.height(10.dp))
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            OutlinedButton(
                onClick = onCreateVm,
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                modifier = Modifier.weight(1f)
            ) {
                Icon(Icons.Default.Add, contentDescription = null, modifier = Modifier.size(16.dp), tint = TerAppColors.Emerald)
                Spacer(Modifier.width(4.dp))
                Text("Buat VM", fontSize = 12.sp, color = TerAppColors.Emerald, maxLines = 1, softWrap = false)
            }
            if (!entry.builtin) {
                OutlinedButton(
                    onClick = onDelete,
                    shape = RoundedCornerShape(10.dp),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp)
                ) {
                    Icon(Icons.Default.Delete, contentDescription = "Hapus Base", modifier = Modifier.size(16.dp), tint = TerAppColors.Error)
                    Spacer(Modifier.width(4.dp))
                    Text("Hapus Base", fontSize = 12.sp, color = TerAppColors.Error, maxLines = 1, softWrap = false)
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun DownloadableBaseCard(
    entry: DistroEntry,
    isDownloading: Boolean,
    onDownload: () -> Unit
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(TerAppColors.Surface)
            .border(1.dp, TerAppColors.Border, RoundedCornerShape(12.dp))
            .padding(14.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.Top
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    entry.name,
                    color = TerAppColors.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
                Spacer(Modifier.height(4.dp))
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    Text(
                        "${entry.family} · ${entry.arch}",
                        color = TerAppColors.Cyan,
                        fontSize = 11.sp,
                        fontFamily = MonoFont,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
            Spacer(Modifier.width(10.dp))
            OutlinedButton(
                onClick = onDownload,
                enabled = !isDownloading,
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp)
            ) {
                Icon(Icons.Default.Download, contentDescription = null, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(4.dp))
                Text("Unduh", fontSize = 12.sp, maxLines = 1, softWrap = false)
            }
        }
        Spacer(Modifier.height(6.dp))
        Text(entry.notes, color = TerAppColors.TextMuted, fontSize = 11.sp, lineHeight = 16.sp)
    }
}

@Composable
private fun ExternalSourceCard(
    source: ExternalBaseSource,
    isBusy: Boolean,
    onOpenSite: () -> Unit,
    onImport: () -> Unit
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(TerAppColors.Surface)
            .border(1.dp, TerAppColors.Border, RoundedCornerShape(12.dp))
            .padding(14.dp)
    ) {
        Text(
            source.name,
            color = TerAppColors.TextPrimary,
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis
        )
        Spacer(Modifier.height(2.dp))
        Text(
            "${source.family} · ${source.url}",
            color = TerAppColors.Cyan,
            fontSize = 10.sp,
            fontFamily = MonoFont,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        Spacer(Modifier.height(4.dp))
        Text(source.hint, color = TerAppColors.TextMuted, fontSize = 11.sp, lineHeight = 16.sp)
        Spacer(Modifier.height(10.dp))
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            OutlinedButton(
                onClick = onOpenSite,
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 7.dp),
                modifier = Modifier.weight(1f)
            ) {
                Icon(Icons.Default.OpenInBrowser, contentDescription = null, modifier = Modifier.size(16.dp), tint = TerAppColors.Cyan)
                Spacer(Modifier.width(4.dp))
                Text("Buka Situs", fontSize = 12.sp, color = TerAppColors.Cyan, maxLines = 1, softWrap = false)
            }
            OutlinedButton(
                onClick = onImport,
                enabled = !isBusy,
                shape = RoundedCornerShape(10.dp),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 7.dp)
            ) {
                Icon(Icons.Default.UploadFile, contentDescription = null, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(4.dp))
                Text("Impor", fontSize = 12.sp, maxLines = 1, softWrap = false)
            }
        }
    }
}

private fun formatBytes(bytes: Long): String {
    if (bytes <= 0L) return "0 MiB"
    val mib = bytes.toDouble() / (1024.0 * 1024.0)
    return if (mib >= 1024.0) {
        "%.2f GiB".format(mib / 1024.0)
    } else {
        "%.0f MiB".format(mib.coerceAtLeast(1.0))
    }
}
