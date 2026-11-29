<div align="center">

# airbridge

**Use your old network scanner and printer from a Mac, iPhone or iPad, with no drivers to install.**

[![CI](https://github.com/tobhoster/airbridge/actions/workflows/ci.yml/badge.svg)](https://github.com/tobhoster/airbridge/actions/workflows/ci.yml)
[![Image](https://github.com/tobhoster/airbridge/actions/workflows/image.yml/badge.svg)](https://github.com/tobhoster/airbridge/actions/workflows/image.yml)
[![Release](https://img.shields.io/github/v/release/tobhoster/airbridge)](https://github.com/tobhoster/airbridge/releases/latest)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)

</div>

## What is this?

Apple devices only talk to scanners that support **AirScan** and printers that support **AirPrint**. Plenty of perfectly good scanners and printers, many older Brother and Dell models for example, support neither, so your Mac can't see them.

**airbridge fixes that.** It runs on a small always-on Linux computer in your home or office (a home server, a NAS VM, a Raspberry Pi) and acts as a translator: your Mac sees an AirScan scanner and an AirPrint printer, and airbridge passes the work on to the real device.

```mermaid
flowchart LR
  mac["💻 Mac / iPhone / iPad"] -- "scan or print<br/>(AirScan / AirPrint)" --> ab["🔁 airbridge<br/>on a Linux computer"]
  ab -- "in the device's<br/>own language" --> dev["🖨️ Your scanner / printer"]
```

You don't have to tell it which devices you have. It finds them on your network by itself, and it ignores devices that already work with Apple.

## What you need

- **A Linux computer that stays on**, connected to the same network as the scanner or printer. A regular PC or home server works best; a Raspberry Pi 4 or 5 works too, [with limits for Brother scanners](#raspberry-pi--arm).
- **Docker** installed on it ([install guide](https://docs.docker.com/engine/install/)).
- **The scanner or printer switched on** and connected to the network (Wi-Fi or cable).

That's it. Nothing is installed on your Mac, iPhone or iPad.

## Set it up in 3 steps

**1. Start airbridge.** On the Linux computer, run:

```sh
mkdir airbridge && cd airbridge
curl -fsSLO https://raw.githubusercontent.com/tobhoster/airbridge/main/compose.yaml
docker compose up -d
```

This downloads a ready-made setup file and starts airbridge in the background. It restarts by itself after a reboot.

**2. Check it's running.** Open `http://<your-linux-computer>:8090/` in a browser (for example `http://192.168.1.20:8090/`). You'll see the status page: the scanners and printers airbridge is sharing, and any devices it found but couldn't share, with the reason.

<p align="center">
  <img src="docs/images/status-page.png" alt="The airbridge status page, listing one shared scanner and the health of each part" width="560">
</p>

**3. Use it.** Give it a minute after starting, then:

- **Scan on a Mac:** open **Image Capture** (or **Preview → File → Import from Scanner**). Your scanner is listed under **Shared**. If it has a document feeder that scans both sides, you'll see a **Duplex** option.
- **Scan on iPhone / iPad:** use any app that supports AirScan.
- **Print:** open **System Settings → Printers & Scanners → Add Printer** on a Mac, or just hit **Print** on an iPhone or iPad. The printer shows up like any AirPrint printer.

Nothing showing up? See [Troubleshooting](#troubleshooting).

## Which way should I install it?

```mermaid
flowchart TD
  start(["Where will airbridge run?"]) --> linux{"A Linux computer<br/>with Docker?"}
  linux -- "Yes, a normal PC or server" --> compose["✅ Docker Compose<br/>(the 3 steps above)"]
  linux -- "Yes, a Raspberry Pi" --> pi["⚠️ Docker Compose<br/>works, but Brother scanners only via WSD"]
  linux -- "No, a Mac or Windows PC" --> no["❌ Not supported<br/>Docker Desktop can't see the network"]
  linux -- "I'd rather not use Docker" --> brew["⚠️ Homebrew on Linux<br/>you install the drivers yourself"]
  linux -- "A Kubernetes cluster" --> k8s["⚠️ deploy/kubernetes"]
```

| Method | Status | Good for |
|---|---|---|
| [Docker Compose on Linux](#set-it-up-in-3-steps) | ✅ Supported | Almost everyone |
| [`docker run`](#docker-run) | ✅ Supported | People who don't use Compose |
| [Build the image yourself](#build-the-image-yourself) | ✅ Supported | People who'd rather not download a pre-built image |
| [Raspberry Pi / ARM](#raspberry-pi--arm) | ⚠️ Best effort | Low-power setups |
| [Homebrew on Linux](#homebrew-on-linux) | ⚠️ Best effort | Experienced Linux users |
| [Kubernetes](#kubernetes) | ⚠️ Community | Home-lab clusters |
| Docker Desktop on macOS / Windows | ❌ Not supported | Can't see devices on your network |

## Features

- **No setup.** Finds scanners and printers on your network automatically.
- **Scanning** from the glass or the document feeder, including **two-sided (duplex)** scanning when the scanner supports it.
- **Printing**, using the right driver when one exists and a generic one otherwise.
- **Brother support.** Downloads Brother's own scanner driver (brscan4) on first start and checks it hasn't been tampered with.
- **Leaves working devices alone.** Devices that already support AirScan or AirPrint are skipped.
- **Copes with changing IP addresses.** If your router gives a device a new address, airbridge follows it.
- **Status page** that tells you what it found and why anything was skipped.
- **Lightweight.** About 6 MB of memory and almost no CPU when idle.
- Runs on **x86 (amd64)** and **ARM (arm64)**.

## Troubleshooting

Work through these in order:

```mermaid
flowchart TD
  a["Scanner or printer<br/>not showing on the Mac"] --> b{"Does the status page<br/>http://host:8090/ load?"}
  b -- "No" --> b1["airbridge isn't running.<br/>Run: docker compose logs"]
  b -- "Yes" --> c{"Is the device listed<br/>under 'Seen, not bridged'?"}
  c -- "Yes" --> c1["The reason is shown next to it.<br/>See Device notes below."]
  c -- "No, not listed at all" --> d{"Is the device on<br/>and on the same network?"}
  d -- "Not sure" --> d1["Check its network settings.<br/>Try: avahi-browse -rt _ipp._tcp"]
  d -- "Yes" --> e["Check the log and the network<br/>interfaces (step 2 and 4 below)"]
```

1. **Status page.** `http://<host>:8090/` lists every device airbridge saw but didn't share, and why.
2. **Log.** Run `docker compose logs airbridge`. airbridge writes down every decision it makes. If it hasn't found anything 30 seconds after starting, it says so and names the network interfaces it is looking on. To see everything it hears, add `RUST_LOG=info,airbridge=debug` to its environment and restart.
3. **Is the device announcing itself?** On the Linux computer, `avahi-browse -rt _scanner._tcp` lists Brother scanners and `avahi-browse -rt _ipp._tcp` lists printers. If the device isn't listed there, airbridge can't see it either: check the device is on and on the same network.
4. **Network interfaces.** If your computer has more than one network connection, the log line `mDNS: browsing on these interfaces` shows where airbridge looks for devices and the `listening` lines show where your Mac can reach it. If one you need is missing, name them yourself, e.g. `AIRBRIDGE_INTERFACES=eth0,eth1`.

### Common problems

<details>
<summary><strong>airbridge stops with <code>UDP port 5353 is held exclusively by another mDNS responder</code></strong></summary>

Another program on the computer is hogging the network port airbridge needs to find devices. TrueNAS does this by default.

Either run airbridge on a different computer or VM, or in TrueNAS go to **Network → Global Configuration** and untick **mDNS** (TrueNAS then stops announcing itself, e.g. for Time Machine). A normal Linux setup with avahi-daemon is fine; it shares the port.
</details>

<details>
<summary><strong>Nothing shows up when running in Docker Desktop, or in a container without host networking</strong></summary>

airbridge has to see your real network to find devices. It needs a Linux computer and host networking: `network_mode: host` in Compose (already set in the provided file), `--network host` with `docker run`, or `hostNetwork: true` in Kubernetes.
</details>

<details>
<summary><strong>A Brother scanner is listed as skipped</strong></summary>

Either Brother's driver isn't available (Raspberry Pi / ARM, or you set `AIRBRIDGE_BRSCAN4=off`), or the driver doesn't support that model. See [Device notes](#device-notes).
</details>

<details>
<summary><strong>Scans look too dark or too light</strong></summary>

Set `AIRBRIDGE_GAMMA`: values below `1.0` brighten, above `1.0` darken. Try `0.8` or `1.2` first. See [Settings](#settings).
</details>

Still stuck? [Open an issue](https://github.com/tobhoster/airbridge/issues/new/choose); questions are welcome. The form asks for the outputs above.

## Device notes

- **Dell and other rebranded Brother devices** need to be matched to their Brother model. The Dell MFP E514dw (a Brother DCP-L2540DW inside) is built in; add others with `AIRBRIDGE_MODEL_MAP`.
- **Brother scanners that Brother's driver doesn't support are skipped**, with `brscan4 does not support <model>` in the log. The driver knows 402 models. To check yours (replace the model name):

  ```sh
  docker compose exec airbridge sh -c "grep -h '\"MFC-9340CDW\"' /opt/brother/scanner/brscan4/models4/*.ini"
  ```

  No output means it isn't supported.
- **Brother multifunction devices that only announce themselves as a printer** (e.g. some MFC-9340CDW firmware) are still shared as scanners when the printer announcement says it can scan (`Scan=T`).
- **Printers without a specific driver** get a generic PostScript, PCL 6 or PCL 5 one, whichever they support. Brother colour lasers such as the MFC-9340CDW print this way. If none fits, the status page shows `no CUPS driver matches`.

## Settings

You don't need to change anything. If you want to, add these under `environment:` in `compose.yaml` and run `docker compose up -d` again:

| Setting | Default | What it does |
|---|---|---|
| `AIRBRIDGE_NO_SCAN`, `AIRBRIDGE_NO_PRINT` | — | Names or IP addresses of devices to leave alone |
| `AIRBRIDGE_LOCATION` | computer's name | Location shown on the Mac |
| `AIRBRIDGE_INTERFACES` | `auto` | Which network connections to use, e.g. `eth0,eth1`. `auto` looks for devices on every local network and is reachable on the main one(s) |
| `AIRBRIDGE_ALLOW` | local networks | Extra networks (CIDRs) allowed to use airbridge |
| `AIRBRIDGE_MODEL_MAP` | built in | Rebranded Brother models, `Name=BROTHER-MODEL;…` |
| `AIRBRIDGE_PRINTING` | `auto` | `off` to share scanners only |
| `AIRBRIDGE_PORT` | `8090` | Port for the status page and scanning |
| `AIRBRIDGE_BACKEND` | `sane` | `fake` shows a demo scanner, handy for testing |
| `AIRBRIDGE_GAMMA` | `1.0` | Scan brightness (0.1–10). Below 1 brightens, above 1 darkens |
| `AIRBRIDGE_BRSCAN4` | `auto` | `off` skips downloading Brother's scanner driver |
| `RUST_LOG` | `info` | `info,airbridge=debug` for detailed logs; add `mdns_sd=debug` to trace network discovery |

Example:

```yaml
services:
  airbridge:
    environment:
      AIRBRIDGE_LOCATION: "Home office"
      AIRBRIDGE_PRINTING: "off"
```

## Other ways to install

### `docker run`

```sh
docker run -d --name airbridge --network host --restart unless-stopped \
  -v airbridge-data:/var/lib/airbridge \
  ghcr.io/tobhoster/airbridge:latest
```

Add `-e SETTING=value` for any [setting](#settings).

**Image versions:** `:latest` follows the newest code (each release and every change on `main`), `:0.2.0` stays on exactly that release, `:0.2` gets bug-fix releases of 0.2.

### Build the image yourself

This downloads Brother's driver during the build (checking it hasn't been tampered with) and puts it in the image:

```sh
git clone https://github.com/tobhoster/airbridge && cd airbridge
docker build -t airbridge:local .
docker run -d --name airbridge --network host --restart unless-stopped airbridge:local
```

Build options:

| Option | Values | Effect |
|---|---|---|
| `BRSCAN4` | `1` (default), `runtime`, `0` | Put Brother's driver in the image, download it on first start (like the published image), or leave it out |
| `PRINTING` | `1` (default), `0` | `0` leaves out printing (CUPS) |
| `PRINTER_DRIVERS` | package list | Which printer driver packages to include |

Example: `docker build --build-arg PRINTING=0 -t airbridge:scan-only .`

### Raspberry Pi / ARM

Use the same [3 steps](#set-it-up-in-3-steps) on a Raspberry Pi 4 or 5 with the 64-bit Raspberry Pi OS. Printing works as normal. **Brother's scanner driver only exists for regular (x86) PCs**, so on a Pi a Brother scanner only works if it supports a standard called WSD scanning. The Dell MFP E514dw does; many older Brothers don't.

### Homebrew on Linux

For experienced Linux users. You install the scanning and printing pieces (SANE, `sane-airscan`, Brother's brscan4, CUPS) yourself, so problems are harder to track down.

```sh
brew install tobhoster/airbridge/airbridge
brew services start airbridge
```

### Kubernetes

```sh
kubectl apply -k deploy/kubernetes
```

The manifests use `hostNetwork: true`; airbridge can't find devices without it.

## How it works

For the curious:

```mermaid
sequenceDiagram
  participant D as Scanner / printer
  participant A as airbridge
  participant M as Mac
  D-->>A: "I'm here" (mDNS / Bonjour)
  A->>A: Already AirScan / AirPrint? Skip it.<br/>Otherwise pick a driver (SANE / CUPS)
  A-->>M: "AirScan scanner / AirPrint printer here" (mDNS)
  M->>A: Scan request (eSCL) or print job (IPP)
  A->>D: Same job via SANE or CUPS
  D->>A: Scanned pages / job done
  A->>M: Scanned pages / job status
```

- **Discovery:** devices announce themselves on the network using mDNS (Apple calls it Bonjour). airbridge listens, and for each device that lacks AirScan or AirPrint it announces one on the device's behalf.
- **Scanning** goes through [SANE](http://www.sane-project.org/) (with `sane-airscan` and, for Brother, brscan4) and is served to Apple devices as eSCL.
- **Printing** goes through CUPS.
- It's a single Rust program that starts in about 25 ms. Benchmarks are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Contributing

Bug reports, reports of devices that do or don't work, and pull requests are all welcome. [CONTRIBUTING.md](CONTRIBUTING.md) covers the tests, benchmarks, fuzzing and how the published image is built.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in airbridge by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

Brother's brscan4 driver is proprietary and is not part of this repository or of the published image. The image downloads it from Brother on first start (a local build downloads it during the build), and both check its SHA-256 checksum.
