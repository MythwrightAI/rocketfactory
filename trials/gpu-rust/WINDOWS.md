# Running rf-gpu on Windows

Run on the owner's RTX 4070 Ti on 2026-12-14 (card rocketfactory-22), with these commands started from WSL through
its interop: correct at 8192, median 9.8 ms ([the results](../../docs/trials-results.md), *On the RTX, 2026-12-14*).
Everything comes from this WSL machine (distro `Ubuntu-26.04`), so nothing is downloaded.

## Build it (in WSL)

From the repository, inside the memory cap (`RF_CAPPED`, trials/BRIEF.md), with cargo-zigbuild on `PATH` or its
folder in `RF_ZIGBUILD`:

```sh
cd trials/gpu-rust
"$RF_CAPPED" ./build-windows
```

That puts `rf-gpu.exe` (about 4 MB) and `compare.exe` (the trials' checker, `trials/check/compare.c` built for
Windows) in `target/x86_64-pc-windows-gnu/release/`. The program uses Vulkan, which the NVIDIA driver installs.

## Copy, run at 8192 with 5 reps, and compare (in PowerShell)

The golden file is `target/golden/composite-8192.raw` on this machine (512 MB), copied beside the program. The
program runs in `rf-gpu/` under `RF_WINDOWS_SCRATCH`, a folder on the Windows side as WSL sees it (trials/BRIEF.md);
`wslpath -w "$RF_WINDOWS_SCRATCH/rf-gpu"` in WSL prints it as Windows names it, for `$here` below.

`$wsl` is the repository as Windows sees it: `\\wsl.localhost\<distro>\` and then its path in WSL, with
backslashes (`wslpath -w .` in WSL, run from the repository, prints it).

```powershell
$wsl  = '<the repository, from wslpath -w>'
$here = '<RF_WINDOWS_SCRATCH\rf-gpu, from wslpath -w>'
New-Item -ItemType Directory -Force $here | Out-Null
Copy-Item "$wsl\trials\gpu-rust\target\x86_64-pc-windows-gnu\release\rf-gpu.exe" $here
Copy-Item "$wsl\trials\gpu-rust\target\x86_64-pc-windows-gnu\release\compare.exe" $here
Copy-Item "$wsl\target\golden\composite-8192.raw" $here
Set-Location $here
.\rf-gpu.exe composite --size 8192 --reps 5 --out "$here\gpu-composite-8192.raw"
.\compare.exe "$here\gpu-composite-8192.raw" "$here\composite-8192.raw" 8
```

- The run prints a line to standard error first: the adapter, the megabytes of layers and how many chunks they
  were cut into. It should name the RTX 4070 Ti and `Vulkan`.
- Then one JSON line a rep: `ms` is the dispatch to completion, `upload_ms` (once, repeated on every line) and
  `readback_ms` beside it. The figure for the trial is the median `ms` of the five.
- `compare.exe` prints `{"ok":true,...}` and exits 0 when every value is within 8.
- If it picks another adapter, set `$env:WGPU_ADAPTER_NAME = '4070'` and run it again.
- It needs about 4.5 GB of video memory and 5 GB of the machine's memory at its peak.

To check from WSL instead of `compare.exe`, the output may be compared where it is, from the repository:

```sh
target/bin/compare "$RF_WINDOWS_SCRATCH/rf-gpu/gpu-composite-8192.raw" \
  target/golden/composite-8192.raw 8
```

Afterwards `Remove-Item -Recurse $here` takes the 1 GB of files away.
