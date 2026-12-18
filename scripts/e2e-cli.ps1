<#
.SYNOPSIS
  End-to-end verification of `yelloud-cli.exe` (`bench` and `process` WAV roundtrip).
#>
param(
  [Parameter(Mandatory = $true)]
  [string]$CliExe
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $CliExe)) {
  throw "yelloud-cli.exe not found at: $CliExe"
}

Write-Host "==> Running yelloud-cli bench (350%, laptop)"
$benchOut = & $CliExe bench --volume 350 --preset laptop 2>&1 | Out-String
if ($LASTEXITCODE -ne 0) {
  throw "yelloud-cli bench failed (exit $LASTEXITCODE):`n$benchOut"
}
Write-Host $benchOut

if ($benchOut -notmatch "Processing time:.*?\(([\d\.]+)% single-core CPU\)") {
  throw "Could not parse CPU usage from bench output"
}
$cpuPct = [double]$Matches[1]
if ($cpuPct -gt 20.0) {
  throw "DSP single-core CPU too high: $cpuPct%"
}

if ($benchOut -notmatch "Absolute Max Sample Peak across 10s:\s*([-\d\.]+)\s*dBFS") {
  throw "Could not parse max sample peak from bench output"
}
$peakDb = [double]$Matches[1]
if ($peakDb -gt -0.4) {
  throw "Peak exceeded ceiling (-0.50 dBTP): $peakDb dBFS"
}

Write-Host "==> Generating synthetic stereo WAV fixture"
$tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("yelloud-cli-e2e-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmpDir | Out-Null

try {
  $inWav = Join-Path $tmpDir "input.wav"
  $outWav = Join-Path $tmpDir "output.wav"

  $sampleRate = 48000
  $channels = 2
  $durationSec = 2
  $frames = $sampleRate * $durationSec
  $amplitude = [Math]::Pow(10.0, -26.0 / 20.0) # -26 dBFS quiet tone

  # Write standard 16-bit PCM stereo WAV
  $dataBytes = $frames * $channels * 2
  $fs = [System.IO.File]::Create($inWav)
  $bw = New-Object System.IO.BinaryWriter($fs)
  try {
    $bw.Write([System.Text.Encoding]::ASCII.GetBytes("RIFF"))
    $bw.Write([uint32](36 + $dataBytes))
    $bw.Write([System.Text.Encoding]::ASCII.GetBytes("WAVE"))
    $bw.Write([System.Text.Encoding]::ASCII.GetBytes("fmt "))
    $bw.Write([uint32]16)
    $bw.Write([uint16]1) # PCM
    $bw.Write([uint16]$channels)
    $bw.Write([uint32]$sampleRate)
    $bw.Write([uint32]($sampleRate * $channels * 2))
    $bw.Write([uint16]($channels * 2))
    $bw.Write([uint16]16)
    $bw.Write([System.Text.Encoding]::ASCII.GetBytes("data"))
    $bw.Write([uint32]$dataBytes)

    $inSumSq = 0.0
    for ($i = 0; $i -lt $frames; $i++) {
      $s = $amplitude * [Math]::Sin(2.0 * [Math]::PI * 1000.0 * $i / $sampleRate)
      $pcm = [int16][Math]::Round($s * 32767.0)
      $bw.Write($pcm)
      $bw.Write($pcm)
      if ($i -ge $sampleRate) {
        $inSumSq += $s * $s
      }
    }
  } finally {
    $bw.Dispose()
    $fs.Dispose()
  }

  Write-Host "==> Running yelloud-cli process (300%, clean)"
  $procOut = & $CliExe process --input $inWav --output $outWav --volume 300 --preset clean --ceiling=-0.5 2>&1 | Out-String
  if ($LASTEXITCODE -ne 0) {
    throw "yelloud-cli process failed (exit $LASTEXITCODE):`n$procOut"
  }
  Write-Host $procOut

  if (-not (Test-Path -LiteralPath $outWav)) {
    throw "Output WAV was not created"
  }

  # Inspect output IEEE Float32 WAV header & samples
  $bytes = [System.IO.File]::ReadAllBytes($outWav)
  $riff = [System.Text.Encoding]::ASCII.GetString($bytes, 0, 4)
  $wave = [System.Text.Encoding]::ASCII.GetString($bytes, 8, 4)
  if ($riff -ne "RIFF" -or $wave -ne "WAVE") {
    throw "Output file is not a valid WAV container ($riff/$wave)"
  }

  $audioFmt = [BitConverter]::ToUInt16($bytes, 20)
  $outCh = [BitConverter]::ToUInt16($bytes, 22)
  $outSr = [BitConverter]::ToUInt32($bytes, 24)
  $outBits = [BitConverter]::ToUInt16($bytes, 34)
  # 3 = WAVE_FORMAT_IEEE_FLOAT, 65534 (0xFFFE) = WAVE_FORMAT_EXTENSIBLE (used by hound for 32-bit float)
  if (($audioFmt -ne 3 -and $audioFmt -ne 65534) -or $outCh -ne 2 -or $outSr -ne 48000 -or $outBits -ne 32) {
    throw "Unexpected output WAV format: fmt=$audioFmt ch=$outCh sr=$outSr bits=$outBits"
  }

  # Locate data chunk
  $offset = 12
  $dataOffset = -1
  $dataSize = 0
  while ($offset + 8 -le $bytes.Length) {
    $chunkId = [System.Text.Encoding]::ASCII.GetString($bytes, $offset, 4)
    $chunkSize = [BitConverter]::ToUInt32($bytes, $offset + 4)
    if ($chunkId -eq "data") {
      $dataOffset = $offset + 8
      $dataSize = [int]$chunkSize
      break
    }
    $offset += 8 + [int]$chunkSize + ([int]$chunkSize % 2)
  }
  if ($dataOffset -lt 0) {
    throw "Could not find data chunk in output WAV"
  }

  $expectedBytes = $frames * $channels * 4
  if ($dataSize -ne $expectedBytes) {
    throw "Output WAV data size mismatch: got $dataSize, expected $expectedBytes"
  }

  $outSumSq = 0.0
  $maxAbs = 0.0
  $ceiling = [Math]::Pow(10.0, -0.5 / 20.0) + 0.002
  for ($i = 0; $i -lt $frames; $i++) {
    $left = [BitConverter]::ToSingle($bytes, $dataOffset + $i * 8)
    if ([Single]::IsNaN($left) -or [Single]::IsInfinity($left)) {
      throw "Output WAV contains non-finite sample at frame $i"
    }
    $abs = [Math]::Abs($left)
    if ($abs -gt $maxAbs) { $maxAbs = $abs }
    if ($i -ge $sampleRate) {
      $outSumSq += $left * $left
    }
  }

  $gainDb = 10.0 * [Math]::Log10(($outSumSq / $sampleRate) / ($inSumSq / $sampleRate))
  Write-Host ("Verified WAV E2E: gain={0:+0.00;-0.00} dB, max_peak={1:0.0000}" -f $gainDb, $maxAbs)

  if ($gainDb -lt 6.0) {
    throw "Expected at least +6 dB boost on -26 dBFS tone at 300%, got $gainDb dB"
  }
  if ($maxAbs -gt $ceiling) {
    throw "Output sample peak $maxAbs exceeded ceiling $ceiling"
  }

  Write-Host "CLI E2E PASSED"
} finally {
  Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
