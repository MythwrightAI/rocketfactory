# Running rf-gpu on Windows

Not yet run on Windows: running it on the owner's RTX 4070 Ti waits for the owner's word. These are the commands
for when it is given. Everything comes from this WSL machine (distro `Ubuntu-26.04`), so nothing is downloaded.

## Build it (in WSL)

```sh
cd ~/mw-2/rocketfactory/trials/gpu-rust
/home/you/mw-2/compare/target/capped.sh ./build-windows
```

That puts `rf-gpu.exe` (about 4 MB) and `compare.exe` (the trials' checker, `trials/check/compare.c` built for
Windows) in `target/x86_64-pc-windows-gnu/release/`. The program uses Vulkan, which the NVIDIA driver installs.

## Copy, run at 8192 with 5 reps, and compare (in PowerShell)

The golden file is `target/golden/composite-8192.raw` on this machine (512 MB), copied beside the program.

```powershell
$wsl  = '\\wsl.localhost\Ubuntu-26.04\home\you\mw-2\rocketfactory'
$here = "$env:LOCALAPPDATA\rf-gpu"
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

To check from WSL instead of `compare.exe`, the output may be compared where it is:

```sh
~/mw-2/rocketfactory/target/bin/compare "/mnt/c/Users/<you>/AppData/Local/rf-gpu/gpu-composite-8192.raw" \
  ~/mw-2/rocketfactory/target/golden/composite-8192.raw 8
```

Afterwards `Remove-Item -Recurse "$env:LOCALAPPDATA\rf-gpu"` takes the 1 GB of files away.
