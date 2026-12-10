param(
    [string]$OutDir = $PSScriptRoot
)

Add-Type -AssemblyName System.Drawing

function New-Canvas([int]$w, [int]$h, [System.Drawing.Color]$bg) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
    $g.Clear($bg)
    return @{ Bmp = $bmp; G = $g }
}

# 1. note_screenshot.png: Clean H1 heading, bullet list, and 3x3 ruled table
$c1 = New-Canvas 920 680 ([System.Drawing.Color]::White)
$g = $c1.G
$black = [System.Drawing.Brushes]::Black
$darkPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(40, 40, 40), 2)

$fH1 = New-Object System.Drawing.Font("Arial", 32, [System.Drawing.FontStyle]::Bold)
$fBody = New-Object System.Drawing.Font("Arial", 16, [System.Drawing.FontStyle]::Regular)
$fBold = New-Object System.Drawing.Font("Arial", 16, [System.Drawing.FontStyle]::Bold)

$g.DrawString("Weekly Architecture Notes", $fH1, $black, 48, 36)
$g.DrawString("- Combine deterministic layout cleanup with fast ONNX text detection", $fBody, $black, 52, 118)
$g.DrawString("- Keep memory near zero when idle in note taking apps", $fBody, $black, 52, 154)
$g.DrawString("- Escalate only math formulas and low confidence crops", $fBody, $black, 52, 190)

# Draw 3x3 ruled table
$tx = 52; $ty = 260; $colW = @(220, 220, 260); $rowH = 54
$totalW = $colW[0] + $colW[1] + $colW[2]
$totalH = $rowH * 3
for ($r = 0; $r -le 3; $r++) {
    $y = $ty + $r * $rowH
    $g.DrawLine($darkPen, $tx, $y, $tx + $totalW, $y)
}
$cx = $tx
for ($c = 0; $c -le 3; $c++) {
    $g.DrawLine($darkPen, $cx, $ty, $cx, $ty + $totalH)
    if ($c -lt 3) { $cx += $colW[$c] }
}

$rows = @(
    @("Engine", "Footprint", "Strength"),
    @("Tesseract", "CPU Small", "Deskew and Layout"),
    @("apex-ocr", "Rust Hybrid", "Fast Markdown Export")
)
for ($r = 0; $r -lt 3; $r++) {
    $cx = $tx + 12
    for ($c = 0; $c -lt 3; $c++) {
        $font = if ($r -eq 0) { $fBold } else { $fBody }
        $g.DrawString($rows[$r][$c], $font, $black, $cx, $ty + $r * $rowH + 14)
        $cx += $colW[$c]
    }
}

$c1.Bmp.Save((Join-Path $OutDir "note_screenshot.png"), [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $c1.Bmp.Dispose()

# 2. whiteboard_photo.png: ~6 deg skew + uneven illumination shadow gradient + mild noise
$c2 = New-Canvas 960 600 ([System.Drawing.Color]::FromArgb(242, 240, 234))
$g = $c2.G
$gradBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
    (New-Object System.Drawing.Point(0, 0)),
    (New-Object System.Drawing.Point(960, 600)),
    [System.Drawing.Color]::FromArgb(248, 246, 240),
    [System.Drawing.Color]::FromArgb(155, 152, 145)
)
$g.FillRectangle($gradBrush, 0, 0, 960, 600)

$g.TranslateTransform(480, 300)
$g.RotateTransform(6.0)
$g.TranslateTransform(-480, -300)

$wbBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(28, 34, 48))
$g.DrawString("Sprint Planning Whiteboard", $fH1, $wbBrush, 90, 80)
$g.DrawString("1. Ship pure Rust image preprocessing", $fBody, $wbBrush, 100, 170)
$g.DrawString("2. Benchmark cold start and peak memory", $fBody, $wbBrush, 100, 225)
$g.DrawString("3. Verify Markdown tables and formulas", $fBody, $wbBrush, 100, 280)

# Add mild Gaussian-like speckle noise
$rng = New-Object System.Random(42)
for ($i = 0; $i -lt 3500; $i++) {
    $px = $rng.Next(0, 960)
    $py = $rng.Next(0, 600)
    $cur = $c2.Bmp.GetPixel($px, $py)
    $delta = $rng.Next(-14, 15)
    $nr = [Math]::Min(255, [Math]::Max(0, [int]$cur.R + $delta))
    $ng = [Math]::Min(255, [Math]::Max(0, [int]$cur.G + $delta))
    $nb = [Math]::Min(255, [Math]::Max(0, [int]$cur.B + $delta))
    $c2.Bmp.SetPixel($px, $py, [System.Drawing.Color]::FromArgb($nr, $ng, $nb))
}

$c2.Bmp.Save((Join-Path $OutDir "whiteboard_photo.png"), [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $c2.Bmp.Dispose()

# 3. two_column_math.png: Two columns + math formula line
$c3 = New-Canvas 1040 640 ([System.Drawing.Color]::White)
$g = $c3.G
$fH2 = New-Object System.Drawing.Font("Arial", 22, [System.Drawing.FontStyle]::Bold)
$fMath = New-Object System.Drawing.Font("Consolas", 18, [System.Drawing.FontStyle]::Bold)

$g.DrawString("Left Column Overview", $fH2, $black, 48, 48)
$g.DrawString("Rust preprocessing runs in parallel", $fBody, $black, 48, 105)
$g.DrawString("across CPU cores with low overhead.", $fBody, $black, 48, 138)
$g.DrawString("XY cut recovers clean column order.", $fBody, $black, 48, 171)

$g.DrawString("Right Column Equations", $fH2, $black, 560, 48)
$g.DrawString("Energy equivalence relation:", $fBody, $black, 560, 105)
$g.DrawString("E = mc^2 + p^2 / 2m", $fMath, $black, 560, 148)
$g.DrawString("Low confidence math triggers Tier 2.", $fBody, $black, 560, 200)

$c3.Bmp.Save((Join-Path $OutDir "two_column_math.png"), [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $c3.Bmp.Dispose()

# 4. complex_math.png: Displayed equations with integral, square root, Greek symbols, and powers
$c4 = New-Canvas 880 420 ([System.Drawing.Color]::White)
$g = $c4.G
$fCambria = New-Object System.Drawing.Font("Cambria Math", 28, [System.Drawing.FontStyle]::Regular)
$g.DrawString("Gaussian Integral & Quadratic Formula", $fH2, $black, 48, 42)
$g.DrawString([char]0x222B + "_0^" + [char]0x221E + " e^(-x^2) dx = " + [char]0x221A + [char]0x03C0 + " / 2", $fCambria, $black, 64, 125)
$g.DrawString("x = (-b " + [char]0x00B1 + " " + [char]0x221A + "(b^2 - 4ac)) / 2a", $fCambria, $black, 64, 215)
$c4.Bmp.Save((Join-Path $OutDir "complex_math.png"), [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $c4.Bmp.Dispose()

# 5. handwriting_note.png: Cursive script font simulating handwritten notebook lines
$c5 = New-Canvas 920 480 ([System.Drawing.Color]::FromArgb(252, 251, 246))
$g = $c5.G
$inkBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(24, 42, 96))
$fScript = New-Object System.Drawing.Font("Segoe Script", 26, [System.Drawing.FontStyle]::Regular)
$g.DrawString("Meeting notes from Thursday", $fScript, $inkBrush, 60, 65)
$g.DrawString("Review the quarterly budget", $fScript, $inkBrush, 60, 165)
$g.DrawString("Send summary to the team", $fScript, $inkBrush, 60, 265)
$c5.Bmp.Save((Join-Path $OutDir "handwriting_note.png"), [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $c5.Bmp.Dispose()

Write-Output "Generated 5 PNG fixtures in $OutDir"
