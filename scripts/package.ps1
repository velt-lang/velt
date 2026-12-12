# Build a release Velt toolchain and assemble dist/velt-<version>-<host triple>/ (+ .zip and
# .tar.gz).
#
# Layout (see https://veltlang.com/docs/tooling/platforms/):
#   bin/velt.exe  bin/velt-launcher.exe (installed as <root>\bin\velt.exe, #948)
#   lib/velt_support.lib  lib/velt_rt_shared.dll(.lib)  lib/NATIVE_LIBS.md
#   lib/velt/lld.exe  lib/targets/<triple>/ (link kit)
#   lib/wasm32-unknown-unknown/{libvelt_support.a,libc.a} (what WebAssembly programs and Workers link)
#   lib/hooks/<host>/*.{o,manifest} (the prebuilt hook modules' objects)
# and the target pack dist/velt-<version>-target-<triple>.tar.gz (`velt target add`).
#   std/** (without its *.test.velt files)  share/velt/lldb/velt_lldb.py  share/velt/warm/*.velt  README.md  LICENSE-MIT  LICENSE-APACHE  NOTICE
#
# With the bundled linker, velt.exe, velt-launcher.exe and velt_rt_shared.dll are linked with it
# too (lld-link, the kit's startup object and the Universal CRT), so none needs the Visual C++ runtime
# (vcruntime140.dll) on the machine they run on.
#
# Usage: pwsh scripts/package.ps1 [-StdDir <dir>] [-SkipBuild] [-NoArchive] [-Lld <path>] [-NoBundledLinker]
#   -StdDir           std sources to ship (default: <repo>/std)
#   -SkipBuild        reuse the existing release build
#   -NoArchive        only assemble the directory
#   -Lld              the lld.exe to bundle (scripts/build-lld.ps1 builds one; default: build it
#                     once into $env:VELT_LLD_CACHE, %LOCALAPPDATA%\velt\lld-<LLVM version>)
#   -NoBundledLinker  ship no lld and no link kit (programs link with link.exe)
param(
    [string]$StdDir = "",
    [switch]$SkipBuild,
    [switch]$NoArchive,
    [string]$Lld = $env:VELT_LLD,
    [switch]$NoBundledLinker
)
$ErrorActionPreference = "Stop"

$Repo = Split-Path -Parent $PSScriptRoot
if (-not $StdDir) { $StdDir = Join-Path $Repo "std" }
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Repo "target" }

$Version = (Select-String -Path (Join-Path $Repo "Cargo.toml") -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$HostTriple = ((rustc -vV) | Where-Object { $_ -like "host:*" }) -replace "^host:\s*", ""
if (-not $Version -or -not $HostTriple) { throw "could not determine the version or host triple" }

$Manifest = Join-Path $Repo "Cargo.toml"
$Release = Join-Path $TargetDir "release"
$Name = "velt-$Version-$HostTriple"
$Dist = Join-Path $Repo "dist"
$Out = Join-Path $Dist $Name
if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
foreach ($d in @("bin", "lib", "std", "share\velt\lldb", "share\velt\warm")) { New-Item -ItemType Directory -Force (Join-Path $Out $d) | Out-Null }

if (-not $SkipBuild) {
    Write-Host "building release velt + velt_support + velt_rt_shared + velt-kit..."
    cargo build --release -p veltc -p velt_launcher -p velt_support -p velt_rt_shared -p velt_link --manifest-path $Manifest
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    Write-Host "building the WebAssembly runtime..."
    cargo build --release -p velt_support --target wasm32-unknown-unknown --manifest-path $Manifest
    if ($LASTEXITCODE -ne 0) { throw "cargo build of the WebAssembly runtime failed" }
}

# The bundled linker (crates/velt_link/src/bundled.rs): lld.exe plus the link kit.
if (-not $NoBundledLinker) {
    if (-not $Lld) {
        $LlvmVersion = (Select-String -Path (Join-Path $PSScriptRoot "build-lld.sh") -Pattern '^VERSION=\$\{LLVM_VERSION:-(.+)\}$').Matches[0].Groups[1].Value
        $Cache = if ($env:VELT_LLD_CACHE) { $env:VELT_LLD_CACHE } else { Join-Path $env:LOCALAPPDATA "velt\lld-$LlvmVersion" }
        if (-not (Test-Path (Join-Path $Cache "lld.exe"))) {
            pwsh -NoProfile -File (Join-Path $PSScriptRoot "build-lld.ps1") -OutDir $Cache -Version $LlvmVersion
            if ($LASTEXITCODE -ne 0) { throw "building lld failed" }
        }
        $Lld = Join-Path $Cache "lld.exe"
    }
    $LldDir = Join-Path $Out "lib\velt"
    New-Item -ItemType Directory -Force $LldDir | Out-Null
    Copy-Item $Lld (Join-Path $LldDir "lld.exe")
    Copy-Item (Join-Path $Repo "crates/velt_link/kit/licenses/LLVM-LICENSE.txt") (Join-Path $LldDir "LICENSE.txt")
    $Kit = Join-Path $Out "lib\targets\$HostTriple"
    & (Join-Path $Release "velt-kit.exe") build --target $HostTriple --lld (Join-Path $LldDir "lld.exe") --out $Kit
    if ($LASTEXITCODE -ne 0) { throw "building the link kit failed" }

    if (-not $SkipBuild) {
        # Relink velt.exe and the shared runtime DLL with lld-link (lld picks the flavor from its
        # file name) against the kit instead of the MSVC libraries.
        $LinkDir = Join-Path $TargetDir "lld-link"
        New-Item -ItemType Directory -Force $LinkDir | Out-Null
        Copy-Item $Lld (Join-Path $LinkDir "lld-link.exe")
        $KitLibs = Get-ChildItem (Join-Path $Kit "*.lib") | ForEach-Object { "-Clink-arg=$($_.Name)" }
        $Common = @("-Clinker=$(Join-Path $LinkDir 'lld-link.exe')", "-Clink-arg=/NODEFAULTLIB", "-Clink-arg=/LIBPATH:$Kit") + $KitLibs
        Write-Host "linking velt.exe with lld-link..."
        cargo rustc --release -p veltc --bin velt --manifest-path $Manifest -- @Common "-Clink-arg=$(Join-Path $Kit 'velt_crt.obj')"
        if ($LASTEXITCODE -ne 0) { throw "linking velt.exe with lld-link failed" }
        Write-Host "linking velt-launcher.exe with lld-link..."
        cargo rustc --release -p velt_launcher --bin velt-launcher --manifest-path $Manifest -- @Common "-Clink-arg=$(Join-Path $Kit 'velt_crt.obj')"
        if ($LASTEXITCODE -ne 0) { throw "linking velt-launcher.exe with lld-link failed" }
        Write-Host "linking velt_rt_shared.dll with lld-link..."
        cargo rustc --release -p velt_rt_shared --lib --manifest-path $Manifest -- @Common "-Clink-arg=$(Join-Path $Kit 'velt_crt_dll.obj')"
        if ($LASTEXITCODE -ne 0) { throw "linking velt_rt_shared.dll with lld-link failed" }
    }
}

$Exe = Join-Path $Release "velt.exe"
$Launcher = Join-Path $Release "velt-launcher.exe"
$RtLib = Join-Path $Release "velt_support.lib"
# The shared runtime debug builds link (crates/velt_rt_shared): the DLL and its import library.
$SharedRt = @((Join-Path $Release "velt_rt_shared.dll"), (Join-Path $Release "velt_rt_shared.dll.lib"))
$WasmRt = Join-Path $TargetDir "wasm32-unknown-unknown/release/libvelt_support.a"
foreach ($f in @($Exe, $Launcher, $RtLib, $WasmRt) + $SharedRt) {
    if (-not (Test-Path $f -PathType Leaf)) { throw "missing build output: $f" }
}

Copy-Item $Exe, $Launcher (Join-Path $Out "bin")
Copy-Item $RtLib (Join-Path $Out "lib")
foreach ($f in $SharedRt) { Copy-Item $f (Join-Path $Out "lib") }
Copy-Item (Join-Path $Repo "crates/velt_rt/NATIVE_LIBS.md") (Join-Path $Out "lib")
# Where `velt` looks for it beside the toolchain (crates/velt_link: find_runtime_lib_for).
$WasmDir = Join-Path $Out "lib\wasm32-unknown-unknown"
New-Item -ItemType Directory -Force $WasmDir | Out-Null
Copy-Item $WasmRt $WasmDir
# Its allocator: wasi-libc's libc.a from rustup's copy (velt_link wasm.rs looks for it beside the
# runtime), with its licenses.
$RustLib = Join-Path (rustc --print sysroot) "lib\rustlib"
Copy-Item (Join-Path $RustLib "wasm32-wasip1\lib\self-contained\libc.a") $WasmDir
$Licenses = Join-Path $Repo "crates\velt_link\kit\licenses"
Copy-Item (Join-Path $Licenses "wasi-libc-LICENSE.txt") (Join-Path $WasmDir "LICENSE-wasi-libc.txt")
Copy-Item (Join-Path $Licenses "musl-COPYRIGHT.txt") (Join-Path $WasmDir "COPYRIGHT")
# The archives' compiler_builtins includes LLVM's compiler-rt (NOTICE): its license beside each.
Copy-Item (Join-Path $Licenses "LLVM-LICENSE.txt") (Join-Path $WasmDir "LICENSE-LLVM.txt")
Copy-Item (Join-Path $Licenses "LLVM-LICENSE.txt") (Join-Path $Out "lib\LICENSE-LLVM.txt")
Copy-Item (Join-Path $Repo "editors/lldb/velt_lldb.py") (Join-Path $Out "share\velt\lldb")
# The programs `velt cache warm` compiles std into the build cache with.
$WarmDir = Join-Path $Repo "share/velt/warm"
foreach ($p in Get-Content (Join-Path $WarmDir "programs.txt")) {
    if ($p.Trim() -and -not $p.StartsWith("#")) {
        Copy-Item (Join-Path $WarmDir $p.Trim()) (Join-Path $Out "share\velt\warm")
    }
}
if (Test-Path $StdDir -PathType Container) {
    Copy-Item -Recurse (Join-Path $StdDir "*") (Join-Path $Out "std")
    # std's white-box tests (`velt test std/`, docs/internals/design/std-layout.md §9) are not
    # part of the toolchain.
    Get-ChildItem -Path (Join-Path $Out "std") -Recurse -File -Filter "*.test.velt" | Remove-Item -Force
    # The prebuilt hook modules' objects (docs/internals/design/std-object.md "Prebuilt hook
    # modules"): compiled by the velt just built from the std just placed, into
    # lib\hooks\<target>, so that a first build links them without `velt cache warm`. It needs
    # clang, as that does, and a module that does not compile fails the packaging.
    $SavedStd = $env:VELT_STD; $SavedCache = $env:VELT_BUILD_CACHE
    Remove-Item Env:VELT_STD -ErrorAction SilentlyContinue
    $env:VELT_BUILD_CACHE = "off"
    & (Join-Path $Out "bin\velt.exe") cache hooks --out (Join-Path $Out "lib\hooks")
    $HooksExit = $LASTEXITCODE
    # The host of std's JSON generators (veltc generate/shipped.rs), so that a first build using
    # JSON does not compile and link one.
    if ($HooksExit -eq 0) {
        & (Join-Path $Out "bin\velt.exe") cache generator-host --out (Join-Path $Out "lib\generate-host")
        if ($LASTEXITCODE -ne 0) { $HooksExit = $LASTEXITCODE; Write-Warning "velt cache generator-host failed" }
    }
    # std's parsed files (velt_loader std_snapshot.rs), so that a first build does not parse std.
    if ($HooksExit -eq 0) {
        & (Join-Path $Out "bin\velt.exe") cache std-snapshot --out (Join-Path $Out "lib\std-snapshot")
        if ($LASTEXITCODE -ne 0) { $HooksExit = $LASTEXITCODE; Write-Warning "velt cache std-snapshot failed" }
    }
    if ($null -ne $SavedStd) { $env:VELT_STD = $SavedStd }
    if ($null -ne $SavedCache) { $env:VELT_BUILD_CACHE = $SavedCache } else { Remove-Item Env:VELT_BUILD_CACHE -ErrorAction SilentlyContinue }
    if ($HooksExit -ne 0) { throw "velt cache hooks failed (exit $HooksExit)" }
} else {
    Write-Warning "no std sources at $StdDir; shipping an empty std/ (pass -StdDir)"
}

@"
# Velt $Version ($HostTriple)

Install:  get-velt.ps1 -Archive <this .zip> (an asset of every release), or
          pwsh scripts/install.ps1 -Dist <this directory> from a source checkout. Both install it
          as %LOCALAPPDATA%\velt\toolchains\$Version beside other versions, with
          bin\velt-launcher.exe as %LOCALAPPDATA%\velt\bin\velt.exe; or run bin\velt.exe from
          this directory as it is.
Then add ``%LOCALAPPDATA%\velt\bin`` to PATH and run ``velt doctor``.

    velt run hello.velt
    velt new app; cd app; velt run

Layout: bin/ (the velt CLI, and the launcher), lib/ (runtime library linked into every program),
std/ (standard library sources). Full guide: https://veltlang.com/docs/tooling/platforms/.
"@ | Set-Content -Encoding utf8 (Join-Path $Out "README.md")

Copy-Item (Join-Path $Repo "LICENSE-MIT"), (Join-Path $Repo "LICENSE-APACHE"), (Join-Path $Repo "NOTICE") $Out

if (-not $NoBundledLinker) {
    $Size = { param($p) [math]::Round(((Get-ChildItem -Recurse -File $p | Measure-Object Length -Sum).Sum) / 1MB, 1) }
    Write-Host "bundled linker: lld $(& $Size (Join-Path $Out 'lib\velt')) MB, kit $(& $Size (Join-Path $Out 'lib\targets')) MB; toolchain $(& $Size $Out) MB"
}

# The target pack (`velt target add`, https://veltlang.com/docs/tooling/platforms/): this host's runtime and link
# kit, for toolchains on other hosts.
if (-not $NoBundledLinker) {
    $Packs = Join-Path $Dist "packs"
    if (Test-Path $Packs) { Remove-Item -Recurse -Force $Packs }
    $Pack = Join-Path $Packs $HostTriple
    New-Item -ItemType Directory -Force $Packs | Out-Null
    Copy-Item -Recurse (Join-Path $Out "lib\targets\$HostTriple") $Pack
    Copy-Item $RtLib $Pack
    # The runtime bundles third-party crates: their notices and Velt's licenses go along.
    Copy-Item (Join-Path $Repo "NOTICE"), (Join-Path $Repo "LICENSE-MIT"), (Join-Path $Repo "LICENSE-APACHE") $Pack
    $PackName = "velt-$Version-target-$HostTriple.tar.gz"
    $PackFile = Join-Path $Dist $PackName
    if (Test-Path $PackFile) { Remove-Item -Force $PackFile }
    tar.exe -czf $PackFile -C $Packs $HostTriple
    if ($LASTEXITCODE -ne 0) { throw "tar failed" }
    Remove-Item -Recurse -Force $Packs
    Write-Host "target pack: $PackFile ($([math]::Round((Get-Item $PackFile).Length / 1MB, 1)) MB)"
    # The toolchain lists its pack's hash (`velt target add` checks packs against it); the
    # release workflow replaces the list with every target's.
    $Hash = (Get-FileHash -Algorithm SHA256 $PackFile).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText((Join-Path $Out "lib\targets\PACKS.sha256"), "$Hash  $PackName`n")
}

if (-not $NoArchive) {
    $Zip = Join-Path $Dist "$Name.zip"
    if (Test-Path $Zip) { Remove-Item -Force $Zip }
    Compress-Archive -Path $Out -DestinationPath $Zip
    Write-Host "archive: $Zip"
    # The launcher installs toolchains from .tar.gz archives on every OS (velt_toolchain unpacks
    # one format); the installer keeps the .zip.
    $Tgz = Join-Path $Dist "$Name.tar.gz"
    if (Test-Path $Tgz) { Remove-Item -Force $Tgz }
    tar.exe -czf $Tgz -C $Dist $Name
    if ($LASTEXITCODE -ne 0) { throw "tar failed" }
    Write-Host "archive: $Tgz"
}
Write-Host "dist:    $Out"
