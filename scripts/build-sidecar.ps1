param(
  [ValidateSet("windows", "macos", "linux")]
  [string]$Platform = "windows"
)

$ErrorActionPreference = "Stop"

$repo = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$venv = Join-Path $repo "python\.venv-sidecar"
$distRoot = Join-Path $repo "python\dist"
$distDir = Join-Path $distRoot "sber-whisper-sidecar"
$buildDir = Join-Path $repo "python\build"
$scriptPath = Join-Path $repo "python\asr_service.py"

if (!(Test-Path $scriptPath)) { throw "Missing sidecar source: $scriptPath" }

# Проверяем абсолютные пути перед рекурсивной очисткой каталогов сборки.
$pythonRoot = [System.IO.Path]::GetFullPath((Join-Path $repo "python")) + [System.IO.Path]::DirectorySeparatorChar
foreach ($target in @($distDir, $buildDir)) {
  if (![System.IO.Path]::GetFullPath($target).StartsWith($pythonRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "Build output must stay inside $pythonRoot"
  }
}

if (!(Test-Path $venv)) {
  python -m venv $venv
  if ($LASTEXITCODE -ne 0) { throw "Failed to create sidecar venv" }
}

$py = Join-Path $venv "Scripts\python.exe"
if (!(Test-Path $py)) { throw "Python executable not found in venv: $py" }

& $py -m pip install --upgrade pip wheel setuptools
if ($LASTEXITCODE -ne 0) { throw "Failed to update build tools" }
$requirementsName = if ($Platform -eq "windows") { "requirements-windows.txt" } else { "requirements.txt" }
& $py -m pip install -r (Join-Path $repo "python\$requirementsName") pyinstaller
if ($LASTEXITCODE -ne 0) { throw "Failed to install sidecar dependencies" }

& $py -c "import onnx_asr, onnxruntime, sounddevice, numpy; print('onnx-asr:', onnx_asr.__version__, 'ort:', onnxruntime.__version__)"
if ($LASTEXITCODE -ne 0) { throw "ONNX ASR dependency verification failed" }

if (Test-Path $distDir) { Remove-Item -LiteralPath $distDir -Recurse -Force }
if (Test-Path $buildDir) { Remove-Item -LiteralPath $buildDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $distRoot | Out-Null

# Режим onedir исключает распаковку библиотек ONNX Runtime при каждом запуске сайдкара.
$cmd = @(
  "-m", "PyInstaller",
  "--noconfirm", "--clean", "--onedir",
  "--name", "sber-whisper-sidecar",
  "--distpath", $distRoot,
  "--workpath", $buildDir,
  "--specpath", $buildDir,
  "--collect-all", "onnx_asr",
  "--collect-all", "onnxruntime",
  "--collect-all", "huggingface_hub",
  "--collect-data", "sounddevice",
  "--collect-binaries", "sounddevice",
  "--collect-data", "soundfile",
  "--collect-binaries", "soundfile",
  $scriptPath
)
& $py @cmd
if ($LASTEXITCODE -ne 0) { throw "PyInstaller failed" }

$binName = if ($Platform -eq "windows") { "sber-whisper-sidecar.exe" } else { "sber-whisper-sidecar" }
$binPath = Join-Path $distDir $binName
if (!(Test-Path $binPath)) { throw "Sidecar binary was not created: $binPath" }

Write-Output "Built sidecar: $binPath (GigaAM-v4 ONNX)"
