# Serin Player

Media player **ringan berbasis Rust** untuk Windows yang dirancang khusus agar nyaman dipakai marathon **series hasil download batch** (anime, drama, TV series, dll.).

Dibangun dengan **`eframe`/`egui`** (native GUI super ringan, tanpa Electron/WebView2) dan **`mpv` JSON IPC** (hardware decoding penuh, support MKV/MP4/HEVC 10-bit/AV1/dual audio/subtitle ASS/SSA).

## Kenapa Arsitektur Ini?

- **Super ringan & cepat**: Binary release Rust kecil (~3–5 MB) dengan `opt-level = "z"`, `lto = true`, `strip = true`.
- **Zero dependency linking ribet**: Tidak perlu kompilasi C/C++ `libmpv` atau `bindgen` saat build di Windows / GitHub Actions.
- **Kualitas playback setara mpv**: Smooth seeking, subtitle anime ASS/SSA rapi, hardware decoding (`--hwdec=auto-safe`).

## Fitur Utama untuk Series Batch

- **Open Folder / Batch Scan Rekursif**: Otomatis mendeteksi file video (`.mkv`, `.mp4`, `.avi`, `.webm`, `.mov`, `.m4v`, `.ts`, `.flv`, `.wmv`).
- **Natural Episode Sorting**: Mengurutkan `Ep 1`, `Ep 2`, ..., `Ep 10`, `Ep 12` dengan benar (bukan `Ep 1, Ep 10, Ep 2`).
- **Auto-Resume & Riwayat Tonton**: Menyimpan timestamp terakhir per episode di `%APPDATA%\serin-player\history.json` dan menandai otomatis episode selesai (`>= 90%`).
- **Auto-Play Next Episode**: Langsung lanjut ke episode berikutnya begitu episode selesai.
- **Skip Intro / OP**: Tombol & shortcut **`S`** (default `+85s`, bisa diatur sesuai series).
- **Subtitle & Audio Track Switcher**: Ganti subtitle/audio langsung dari panel kontrol.
- **Kontrol Lengkap**: Play/Pause, Seek, Kecepatan (`0.5x`–`2.0x`), Volume, Mute, Fullscreen, Search/Filter episode, dan tandai Watched/Unwatched manual.

## Prasyarat di Windows

Serin Player membutuhkan **`mpv.exe`** sebagai engine pemutar video. Pilih salah satu:

1. **Paling mudah (WinGet)**:
   ```powershell
   winget install shinchiro.mpv
   ```
2. **Portable**:
   Download build `mpv` Windows (misalnya dari shinchiro / sourceforge mpv-player-windows), lalu letakkan `mpv.exe` di:
   - folder yang sama dengan `serin-player.exe`, **atau**
   - subfolder `mpv\mpv.exe` di sebelah `serin-player.exe`.

Serin Player otomatis mendeteksi lokasi `mpv.exe` (juga bisa diatur manual lewat tombol Settings di aplikasi).

## Shortcut Keyboard

| Tombol | Aksi |
| --- | --- |
| `Space` | Play / Pause |
| `Left` / `Right` | Seek `-10s` / `+10s` |
| `Down` / `Up` | Seek `-60s` / `+60s` |
| `S` | Skip Intro / OP (default `+85s`) |
| `N` / `P` | Next / Previous Episode |
| `M` | Mute / Unmute |
| `F` | Toggle Fullscreen di jendela video mpv |

## Push ke Repository GitHub & Auto-Build `.exe`

Folder ini sudah diinisialisasi sebagai Git repository lokal. Untuk membuat repo baru di GitHub dan langsung mendapatkan `serin-player.exe` dari GitHub Actions:

```powershell
# Opsi 1: Menggunakan GitHub CLI (gh)
gh repo create serin-player --public --source=. --remote=origin --push

# Opsi 2: Manual lewat browser github.com -> New Repository
git remote add origin https://github.com/<USERNAME>/serin-player.git
git branch -M main
git push -u origin main

# Buat release otomatis (memicu Release Windows Binary)
git tag v0.1.0
git push origin v0.1.0
```

Setelah di-push, buka tab **Actions** di GitHub untuk mengunduh hasil build `serin-player-windows-x64.zip`.

## Build Lokal (Windows / Rust)

```powershell
cargo test
cargo build --release
```

File hasil build ada di `target\release\serin-player.exe`.

## Lisensi

MIT License — lihat [LICENSE](LICENSE).
