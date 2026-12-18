# Runs the harness for several window counts. For each: waits for the final
# state, then looks at the real desktop to see whether every window shows it.
param([string]$Exe = ".\target\debug\redraw-stall.exe")

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
"SCREEN $($bounds.Width)x$($bounds.Height)"

foreach ($n in 1, 4, 8, 16, 24) {
    $out = "stdout-$n.txt"
    Remove-Item $out -ErrorAction SilentlyContinue
    $env:STALL_WINDOWS = "$n"
    $proc = Start-Process -FilePath $Exe -RedirectStandardOutput $out -RedirectStandardError "stderr-$n.txt" -PassThru -WindowStyle Hidden
    $started = Get-Date

    $final = $false
    while (((Get-Date) - $started).TotalSeconds -lt 100 -and -not $proc.HasExited) {
        if ((Test-Path $out) -and (Select-String -Path $out -Pattern "FINAL_STATE_SET" -Quiet)) { $final = $true; break }
        Start-Sleep -Milliseconds 200
    }
    $wallMs = [int]((Get-Date) - $started).TotalMilliseconds
    $proc.Refresh()
    $cpuMs = [int]$proc.TotalProcessorTime.TotalMilliseconds

    # Nothing else is sent to the app from here on. A window that is still
    # grey two seconds later is showing stale content for good.
    Start-Sleep -Seconds 2

    $bmp = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
    $gfx = [System.Drawing.Graphics]::FromImage($bmp)
    $gfx.CopyFromScreen(0, 0, 0, 0, $bmp.Size)

    $green = 0; $stale = 0; $other = 0
    for ($i = 0; $i -lt $n; $i++) {
        $x = 10 + 190 * ($i % 5) + 12
        $y = 40 + 100 * [math]::Floor($i / 5) + 12
        $px = $bmp.GetPixel($x, $y)
        if ($px.G -gt 150 -and $px.R -lt 80 -and $px.B -lt 80) { $green++ }
        elseif ([math]::Abs($px.R - 60) -lt 25 -and [math]::Abs($px.G - 60) -lt 25) { $stale++ }
        else { $other++; "  window $i at ($x,$y) has unexpected pixel $($px.R),$($px.G),$($px.B)" }
    }
    $bmp.Save("$PWD\screen-$n.png", [System.Drawing.Imaging.ImageFormat]::Png)
    $gfx.Dispose(); $bmp.Dispose()

    $result = if (Test-Path $out) { (Select-String -Path $out -Pattern "^RESULT" | Select-Object -First 1).Line } else { "RESULT none" }
    "$result"
    "SCREEN_CHECK windows=$n final_state_reached=$final fresh=$green stale=$stale unknown=$other cpu_ms=$cpuMs wall_ms=$wallMs cpu_share=$([math]::Round(100 * $cpuMs / [math]::Max($wallMs, 1)))%"

    if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
    Start-Sleep -Milliseconds 500
}
