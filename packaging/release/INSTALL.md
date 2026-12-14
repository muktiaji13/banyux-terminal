# BANYUX Terminal: Release Installation Guide

## Baca Dulu Sebelum Install (System Requirements)

> **PENTING (WAJIB TERPASANG SEBELUM INSTALL):**
> - **OS:** Linux `x86_64` (BANYUX OS, Ubuntu 24.04 LTS+, Debian 13+, Arch Linux, Fedora 40+)
> - **Runtime Libraries:** `GTK4 >= 4.10` (`libgtk-4-1` di Ubuntu/Debian atau `gtk4` di Arch Linux), `GLib 2`, `Pango`, `Cairo`, `gdk-pixbuf2`, dan `hicolor-icon-theme`
> - **User Biasa (Non-Root):** Jangan jalankan `banyux-terminal` sebagai `root` (`sudo banyux-terminal` otomatis ditolak demi keamanan).

---

## Option A: Install `.deb` (BANYUX OS / Ubuntu 24.04+)

```bash
sha256sum -c SHA256SUMS --ignore-missing
sudo apt-get update
sudo apt-get install -y ./banyux-terminal_0.1.2_amd64.deb
```

Setelah selesai, **BANYUX Terminal** langsung muncul di menu aplikasi desktop.

---

## Option B: Install Portable `.tar.gz` (Arch Linux & Distro Linux Lain)

```bash
sha256sum -c SHA256SUMS --ignore-missing
tar -xzf banyux-terminal-0.1.2-linux-x86_64.tar.gz
cd banyux-terminal-0.1.2-linux-x86_64
./install.sh
```

Script `./install.sh` otomatis memasang binary ke `~/.local/bin/banyux-terminal`, icon aplikasi ke `~/.local/share/icons/hicolor/`, serta `.desktop` launcher ke `~/.local/share/applications/org.banyux.Terminal.desktop` supaya langsung muncul di menu pencarian aplikasi.

---

## Option C: Arch Linux (`PKGBUILD`)

```bash
cd packaging/arch
makepkg -si
```
