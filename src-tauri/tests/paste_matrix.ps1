#requires -Version 5.1
<#
  Voxly 0.8: программа-проверка вставки в разные программы (ТЗ, часть 3).

  Что делает:
    1. Ждёт, пока человек не трогает компьютер 45 с (до 10 минут).
    2. Готовит тестовую копию out/voxly.exe: кладёт в её папку данных
       (%APPDATA%\io.github.shainykowfo.voxlytest, НЕ в папку установленного Voxly) два
       элемента истории с нужными текстами и настройки. Прежние файлы
       сохраняет и возвращает в конце.
    3. Открывает свои окна: Блокнот, PowerShell в conhost, Windows Terminal
       (если стоит), Git Bash (mintty) и локальную страницу в новом окне Edge
       (textarea + contenteditable).
    4. Вставляет в каждое окно по 10 раз «Проверка №1 – ёäß “цитата”» и по
       10 раз текст из трёх строк. Вставку запускает та же программа Voxly:
       команда history_paste (общий путь вставки с диктовкой).
    5. Читает результат из окна и сверяет: 100 % верно, ни одной двойной
       вставки. До и после вставки в Блокнот сверяет буфер обмена для
       текста, HTML, картинки и списка из двух файлов.
    6. Закрывает только свои окна и процессы.

  Запуск из корня рабочей папки (после `bash ~/Projects/_voxly-tools/vx.sh app`):
      powershell.exe -NoProfile -ExecutionPolicy Bypass -File src-tauri\tests\paste_matrix.ps1

  Ключи (для отладки):
      -PerTarget 10     сколько вставок каждого текста в каждую программу
      -SkipIdleWait     не ждать 45 с простоя (только если точно никто не за компьютером)
      -Only Notepad,Edge  проверить только эти программы
#>
param(
  [string]$Exe = (Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) 'out\voxly.exe'),
  [int]$PerTarget = 10,
  [switch]$SkipIdleWait,
  [int]$IdleSec = 45,
  [string[]]$Only = @()
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
# -Only Notepad,Edge через -File приходит одной строкой: делим по запятой
$Only = @($Only | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })

# Тексты для вставки (ТЗ).
$TEXT1 = "Проверка №1 – ёäß " + [char]0x201C + "цитата" + [char]0x201D
$TEXT2 = "Первая строка`nВторая строка`nТретья строка"
# Номера элементов истории тестовой копии (не пересекаются с настоящими).
$ID1 = 990001
$ID2 = 990002

$script:Pass = 0
$script:Fail = 0
$script:Skip = 0
$script:Failures = New-Object System.Collections.ArrayList
$script:CdpId = 0

function Write-Head([string]$msg) { Write-Host "`n== $msg"; Write-Host ("-" * ([Math]::Min(72, $msg.Length + 3))) }
function Report-Result([string]$target, [string]$case, [string]$detail, [bool]$ok) {
  if ($ok) {
    $script:Pass++
    Write-Host ("  PASS  {0,-14} {1,-12} {2}" -f $target, $case, $detail) -ForegroundColor Green
  } else {
    $script:Fail++
    [void]$script:Failures.Add("$target / $case : $detail")
    Write-Host ("  FAIL  {0,-14} {1,-12} {2}" -f $target, $case, $detail) -ForegroundColor Red
  }
}
function Report-Skip([string]$target, [string]$why) {
  $script:Skip++
  Write-Host ("  SKIP  {0,-14} {1}" -f $target, $why) -ForegroundColor Yellow
}
function Want([string]$name) {
  return ($Only.Count -eq 0) -or ($Only -contains $name)
}

# ---------- Win32 ----------
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class W32 {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct LASTINPUTINFO { public uint cbSize; public uint dwTime; }
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool f);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LASTINPUTINFO plii);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
}
'@

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

# ---------- окна и клавиши ----------
function Get-TopWindows {
  $list = New-Object System.Collections.ArrayList
  $cb = [W32+EnumProc]{
    param($h, $l)
    if ([W32]::IsWindowVisible($h)) {
      $sb = New-Object Text.StringBuilder 256
      [void][W32]::GetClassName($h, $sb, 256)
      $procId = [uint32]0
      [void][W32]::GetWindowThreadProcessId($h, [ref]$procId)
      $exe = ''
      try { $exe = (Get-Process -Id $procId -ErrorAction Stop).ProcessName } catch {}
      $tb = New-Object Text.StringBuilder 256
      [void][W32]::GetWindowText($h, $tb, 256)
      [void]$list.Add([pscustomobject]@{ Hwnd = $h; Pid = [int]$procId; Class = $sb.ToString(); Title = $tb.ToString(); Exe = $exe })
    }
    return $true
  }
  [void][W32]::EnumWindows($cb, [IntPtr]::Zero)
  return $list
}

# Кто сейчас впереди и что в буфере — для понятной причины ошибки
function Foreground-Info {
  $h = [W32]::GetForegroundWindow()
  foreach ($w in (Get-TopWindows)) { if ($w.Hwnd -eq $h) { return ("$($w.Exe) [$($w.Class)] '$($w.Title)'") } }
  return "hwnd=$h"
}
function Clipboard-Info {
  try {
    $t = [System.Windows.Forms.Clipboard]::GetText()
    return ("clipboard '" + ($t -replace "`r`n", ' ' -replace "`n", ' ') + "'")
  } catch { return 'clipboard unreadable' }
}

function Wait-NewWindow($before, [string]$exePattern, [string]$classPattern = '', [int]$timeoutMs = 15000) {
  $deadline = [DateTime]::UtcNow.AddMilliseconds($timeoutMs)
  $old = @($before | ForEach-Object { $_.Hwnd.ToInt64() })
  while ([DateTime]::UtcNow -lt $deadline) {
    foreach ($w in (Get-TopWindows)) {
      if ($old -contains $w.Hwnd.ToInt64()) { continue }
      if ($exePattern -and ($w.Exe -notmatch $exePattern)) { continue }
      if ($classPattern -and ($w.Class -notmatch $classPattern)) { continue }
      if (-not $classPattern -and $w.Title -eq '') { continue }
      return $w
    }
    Start-Sleep -Milliseconds 250
  }
  return $null
}

function Focus-Window([IntPtr]$h) {
  if ($h -eq [IntPtr]::Zero) { return $false }
  for ($i = 0; $i -lt 16; $i++) {
    if ([W32]::GetForegroundWindow() -eq $h) { return $true }
    [void][W32]::ShowWindow($h, 9) # SW_RESTORE
    $fg = [W32]::GetForegroundWindow()
    $procId = [uint32]0
    $cur = [W32]::GetCurrentThreadId()
    $other = [W32]::GetWindowThreadProcessId($fg, [ref]$procId)
    $attached = $false
    if ($other -ne 0 -and $other -ne $cur) { $attached = [W32]::AttachThreadInput($cur, $other, $true) }
    # нажатие Alt снимает запрет Windows на смену активного окна
    [W32]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero)
    [W32]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
    [void][W32]::BringWindowToTop($h)
    [void][W32]::SetForegroundWindow($h)
    if ($attached) { [void][W32]::AttachThreadInput($cur, $other, $false) }
    Start-Sleep -Milliseconds 130
    if ([W32]::GetForegroundWindow() -eq $h) { return $true }
  }
  return $false
}

function Key-Press([byte]$vk) {
  [W32]::keybd_event($vk, 0, 0, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 35
  [W32]::keybd_event($vk, 0, 2, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 70
}

function Close-AppWindow($w) {
  if (-not $w) { return }
  $h = $w.Hwnd
  if (-not [W32]::IsWindow($h)) { return }
  # mintty при работающем cat показывает диалог «закрыть?» — закрываем процесс, который открыли сами
  if ($w.Exe -match 'mintty') { Stop-Process -Id $w.Pid -Force -ErrorAction SilentlyContinue; return }
  [void][W32]::PostMessage($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) # WM_CLOSE
  for ($i = 0; $i -lt 20; $i++) { Start-Sleep -Milliseconds 150; if (-not [W32]::IsWindow($h)) { return } }
  # Блокнот может спросить «Сохранить изменения?» — отвечаем «Не сохранять» (диалог бывает и в самом окне, и отдельный)
  if ($w.Exe -match 'notepad') {
    Start-Sleep -Milliseconds 600
    foreach ($d in (Get-TopWindows)) {
      if ($d.Exe -match 'notepad') {
        try {
          $root = [System.Windows.Automation.AutomationElement]::FromHandle($d.Hwnd)
          $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
          foreach ($b in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond)) {
            if ($b.Current.Name -match "Don.t save|Do not save|Nicht speichern|Не сохранять|No guardar|No salvar|Ne pas enregistrer|Non salvare|Niet opslaan|Nie zapisuj|Verwerfen|Discard") {
              try { $b.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke() } catch {}
              break
            }
          }
        } catch {}
      }
    }
    for ($i = 0; $i -lt 20; $i++) { Start-Sleep -Milliseconds 150; if (-not [W32]::IsWindow($h)) { return } }
    # свой Блокнот так и не закрылся — закрываем процесс, который открыли сами
    if ([W32]::IsWindow($h)) { Stop-Process -Id $w.Pid -Force -ErrorAction SilentlyContinue }
    return
  }
  # окно всё ещё наше, а других окон у его процесса нет — закрываем процесс
  $others = @(Get-TopWindows | Where-Object { $_.Pid -eq $w.Pid -and $_.Hwnd -ne $h })
  if ($others.Count -eq 0) { Stop-Process -Id $w.Pid -Force -ErrorAction SilentlyContinue }
}

# ---------- чтение текста окон ----------
function Get-UiaText([IntPtr]$h) {
  try {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($h)
    if (-not $root) { return $null }
    # IsTextPatternAvailable — не свойство Current, а привязанное свойство элемента;
    # подходящих элементов бывает несколько (кнопки с подсказками) — берём самый длинный текст
    $avail = [System.Windows.Automation.AutomationElement]::IsTextPatternAvailableProperty
    $els = @()
    if ($root.GetCurrentPropertyValue($avail) -eq $true) { $els += $root }
    $cond = New-Object System.Windows.Automation.PropertyCondition($avail, $true)
    foreach ($e in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond)) { $els += $e }
    $best = $null
    foreach ($e in $els) {
      try {
        $tp = $e.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
        $t = $tp.DocumentRange.GetText(-1)
        if ($null -ne $t -and ($null -eq $best -or $t.Length -gt $best.Length)) { $best = $t }
      } catch {}
    }
    return $best
  } catch { return $null }
}

function Normalize-Text([string]$t) {
  $t = $t -replace "`r`n", "`n" -replace "`r", "`n"
  return $t.TrimEnd([char]10)
}

# Текст консоли: убрать хвостовые пробелы и приглашение продолжения «>> » у строк.
function Normalize-Console([string]$t) {
  $t = $t -replace "`r`n", "`n" -replace "`r", "`n"
  $out = @()
  foreach ($ln in ($t -split "`n")) {
    $x = $ln.TrimEnd() -replace '^>> ?', ''
    $out += $x
  }
  return ($out -join "`n")
}

function Get-Occurrences([string]$hay, [string]$needle) {
  if ($needle -eq '') { return 0 }
  return ([regex]::Matches($hay, [regex]::Escape($needle))).Count
}

function Read-Notepad([IntPtr]$h) {
  $t = Get-UiaText $h
  if ($null -eq $t) { return $null }
  return Normalize-Text $t
}

# ---------- CDP (Chrome DevTools Protocol) ----------
function Connect-Cdp([string]$url) {
  $ws = New-Object System.Net.WebSockets.ClientWebSocket
  $ws.ConnectAsync([Uri]$url, [Threading.CancellationToken]::None).Wait(6000) | Out-Null
  if ($ws.State -ne [System.Net.WebSockets.WebSocketState]::Open) { throw "CDP: cannot connect to $url" }
  return $ws
}

function Invoke-Cdp($ws, [string]$method, $params = @{}) {
  $script:CdpId++
  $id = $script:CdpId
  $msg = @{ id = $id; method = $method; params = $params } | ConvertTo-Json -Depth 8 -Compress
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  $seg = [System.ArraySegment[byte]]::new($bytes)
  $ws.SendAsync($seg, [System.Net.WebSockets.WebSocketMessageType]::Text, $true, [Threading.CancellationToken]::None).Wait(6000) | Out-Null
  $buf = New-Object byte[] 65536
  $deadline = [DateTime]::UtcNow.AddSeconds(10)
  while ([DateTime]::UtcNow -lt $deadline) {
    $ms = New-Object System.IO.MemoryStream
    do {
      $rb = [System.ArraySegment[byte]]::new($buf)
      $task = $ws.ReceiveAsync($rb, [Threading.CancellationToken]::None)
      if (-not $task.Wait(6000)) { throw "CDP: timeout waiting for $method" }
      $res = $task.Result
      $ms.Write($buf, 0, $res.Count)
    } while (-not $res.EndOfMessage)
    $text = [Text.Encoding]::UTF8.GetString($ms.ToArray())
    $obj = $text | ConvertFrom-Json
    if ($obj.id -eq $id) { return $obj }
  }
  throw "CDP: no answer for $method"
}

function Invoke-Js($ws, [string]$js) {
  $r = Invoke-Cdp $ws 'Runtime.evaluate' @{ expression = $js; awaitPromise = $true; returnByValue = $true }
  if ($r.result.exceptionDetails) { throw ("JS error: " + ($r.result.exceptionDetails | ConvertTo-Json -Compress -Depth 6)) }
  return $r.result.result.value
}

# Вставка тестового текста той же программой Voxly (общий путь с диктовкой).
function Paste-Item($ws, [int]$itemId) {
  $r = Invoke-Js $ws "api('history_paste',{id:$itemId}).then(()=>1).catch(e=>'ERR '+e)"
  if ($r -ne 1) { throw "history_paste: $r" }
  Start-Sleep -Milliseconds 2400
}

# ---------- буфер обмена ----------
function Get-Sha([byte[]]$b) {
  $sha = [System.Security.Cryptography.SHA256]::Create()
  try { return ([BitConverter]::ToString($sha.ComputeHash($b)) -replace '-', '').Substring(0, 16) } finally { $sha.Dispose() }
}

function Format-ClipData($v) {
  if ($null -eq $v) { return 'null' }
  if ($v -is [string]) { return 'str:' + $v }
  if ($v -is [byte[]]) { return ('bytes:' + $v.Length + ':' + (Get-Sha $v)) }
  if ($v -is [System.IO.MemoryStream]) { $b = $v.ToArray(); return ('mem:' + $b.Length + ':' + (Get-Sha $b)) }
  if ($v -is [System.IO.Stream]) {
    $ms = New-Object System.IO.MemoryStream
    $v.CopyTo($ms); $b = $ms.ToArray(); return ('stream:' + $b.Length + ':' + (Get-Sha $b))
  }
  if ($v -is [System.Drawing.Image]) {
    $ms = New-Object System.IO.MemoryStream
    $v.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $b = $ms.ToArray(); return ('img:' + $b.Length + ':' + (Get-Sha $b))
  }
  if ($v -is [string[]]) { return 'files:' + ($v -join '|') }
  return $v.GetType().FullName
}

function Get-ClipSnapshot {
  $snap = @()
  $do = [System.Windows.Forms.Clipboard]::GetDataObject()
  if ($null -eq $do) { return @() }
  foreach ($f in $do.GetFormats($false)) {
    $v = $null
    try { $v = $do.GetData($f, $false) } catch { $v = $null }
    # .NET читает HTML до размера блока (с хвостом от округления) — режем по EndHTML, как это делает Voxly
    if ($f -eq 'HTML Format' -and $v -is [string]) {
      $m = [regex]::Match($v, 'EndHTML:(\d{10})')
      if ($m.Success) { $end = [int]$m.Groups[1].Value; if ($end -ge 0 -and $end -le $v.Length) { $v = $v.Substring(0, $end) } }
    }
    $snap += ($f + '=' + (Format-ClipData $v))
  }
  return @($snap | Sort-Object -CaseSensitive)
}

function Set-ClipHtml([string]$inner) {
  $frag = '<!--StartFragment-->' + $inner + '<!--EndFragment-->'
  $head = '<html><body>' + $frag + '</body></html>'
  $enc = [Text.Encoding]::UTF8
  $tpl = "Version:0.9`r`nStartHTML:{0:0000000000}`r`nEndHTML:{1:0000000000}`r`nStartFragment:{2:0000000000}`r`nEndFragment:{3:0000000000}`r`n"
  $base = $enc.GetByteCount(($tpl -f 0, 0, 0, 0))
  $startFrag = $base + $enc.GetByteCount('<html><body>')
  $endFrag = $startFrag + $enc.GetByteCount($frag)
  $endHtml = $base + $enc.GetByteCount($head)
  $hdr = $tpl -f $base, $endHtml, $startFrag, $endFrag
  $bytes = $enc.GetBytes($hdr + $head)
  $do = New-Object System.Windows.Forms.DataObject
  $do.SetData('HTML Format', $false, [System.IO.MemoryStream]::new($bytes))
  [System.Windows.Forms.Clipboard]::SetDataObject($do, $true)
}

function Set-ClipPng {
  $bmp = New-Object System.Drawing.Bitmap 48, 48
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.Clear([System.Drawing.Color]::FromArgb(40, 90, 200))
  $g.FillEllipse([System.Drawing.Brushes]::Orange, 8, 8, 30, 30)
  $g.Dispose()
  [System.Windows.Forms.Clipboard]::SetImage($bmp)
  $bmp.Dispose()
}

# ---------- простой ----------
function Wait-Idle([int]$Seconds = 45) {
  for ($i = 0; $i -lt 120; $i++) {
    $li = [W32+LASTINPUTINFO]::new()
    $li.cbSize = [uint32][System.Runtime.InteropServices.Marshal]::SizeOf([type][W32+LASTINPUTINFO])
    if ([W32]::GetLastInputInfo([ref]$li)) {
      $idle = ([W32]::GetTickCount() - $li.dwTime) / 1000.0
      if ($idle -ge $Seconds) { return $true }
    }
    if ($i -eq 0) { Write-Host "Жду, пока человек не трогает компьютер $Seconds с (Enter не нажимать, окна не открывать)…" }
    Start-Sleep -Seconds 5
  }
  return $false
}

function Write-Utf8NoBom([string]$path, [string]$text) {
  [IO.File]::WriteAllText($path, $text, [Text.UTF8Encoding]::new($false))
}

function Set-JsonProp($obj, [string]$name, $value) {
  if ($obj.PSObject.Properties.Name -contains $name) { $obj.$name = $value }
  else { $obj | Add-Member -NotePropertyName $name -NotePropertyValue $value }
}

# =====================================================================
#  Старт
# =====================================================================
if (-not (Test-Path -LiteralPath $Exe)) {
  Write-Host "Нет тестовой копии: $Exe" -ForegroundColor Red
  Write-Host "Собери её: bash ~/Projects/_voxly-tools/vx.sh app"
  exit 2
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path

if (-not $SkipIdleWait) {
  if (-not (Wait-Idle $IdleSec)) {
    Write-Host "Человек за компьютером. Повтори запуск позже." -ForegroundColor Yellow
    exit 2
  }
}

# ---------- папка данных тестовой копии ----------
$AppDir = Join-Path $env:APPDATA 'io.github.shainykowfo.voxlytest'
if ($AppDir -match 'io\.github\.shainykowfo') { throw "Refusing to touch the installed Voxly data: $AppDir" }
New-Item -ItemType Directory -Force -Path $AppDir | Out-Null
$WorkDir = Join-Path $env:TEMP ('voxly-paste-matrix-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null
$BackupDir = Join-Path $WorkDir 'backup'
New-Item -ItemType Directory -Force -Path $BackupDir | Out-Null

$settingsPath = Join-Path $AppDir 'settings.json'
$historyPath = Join-Path $AppDir 'history.json'
$hadSettings = Test-Path -LiteralPath $settingsPath
$hadHistory = Test-Path -LiteralPath $historyPath
if ($hadSettings) { Copy-Item -LiteralPath $settingsPath -Destination (Join-Path $BackupDir 'settings.json') -Force }
if ($hadHistory) { Copy-Item -LiteralPath $historyPath -Destination (Join-Path $BackupDir 'history.json') -Force }

$script:OpenedWindows = New-Object System.Collections.ArrayList
$script:StartedProcs = New-Object System.Collections.ArrayList
$voxlyWs = $null
$voxlyProc = $null
$edgeWs = $null
$edgeDir = $null
$edgePort = 9388
$tempFiles = New-Object System.Collections.ArrayList

try {
  # ---------- настройки и история тестовой копии ----------
  $s = $null
  if ($hadSettings) { try { $s = Get-Content -LiteralPath $settingsPath -Raw -Encoding UTF8 | ConvertFrom-Json } catch { $s = $null } }
  if (-not $s) { $s = New-Object psobject }
  Set-JsonProp $s 'version' 5
  Set-JsonProp $s 'onboarded' $true
  Set-JsonProp $s 'autostart' $false
  Set-JsonProp $s 'sounds' $false
  Set-JsonProp $s 'pill_idle' $false
  Set-JsonProp $s 'store_history' $true
  Set-JsonProp $s 'store_audio' $false
  Set-JsonProp $s 'keep_clipboard' $false     # проверяем возврат буфера
  Set-JsonProp $s 'continue_text' $false
  Set-JsonProp $s 'paste_to_start' $false
  Set-JsonProp $s 'learn_words' $false
  Set-JsonProp $s 'local_stt' $false
  Set-JsonProp $s 'mute_audio' $false
  Set-JsonProp $s 'hotkeys' ([pscustomobject]@{ dictate = 'RAlt'; handsfree = ''; paste_last = '' })
  Write-Utf8NoBom $settingsPath ($s | ConvertTo-Json -Depth 20)

  $hist = @()
  if ($hadHistory) {
    try { $old = Get-Content -LiteralPath $historyPath -Raw -Encoding UTF8 | ConvertFrom-Json; if ($old) { $hist = @($old) } } catch { $hist = @() }
  }
  $hist = @($hist | Where-Object { $_ -and ($_.id -ne $ID1) -and ($_.id -ne $ID2) })
  $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  $mkItem = {
    param([long]$id, [long]$ts, [string]$text)
    [pscustomobject]@{
      id = $id; ts = $ts; kind = 'dictation'; text = $text; raw = $text; app = 'notepad.exe'; app_path = ''; title = '';
      style = 'default'; lang = ''; words = 0; duration_ms = 0; latency_ms = 0; status = 'ok'; error = ''; audio = $false; letter = $false; edited = $false
    }
  }
  $items = @((& $mkItem $ID1 $now $TEXT1), (& $mkItem $ID2 ($now + 1) $TEXT2)) + $hist
  Write-Utf8NoBom $historyPath (ConvertTo-Json -InputObject @($items) -Depth 8)

  # ---------- запуск тестовой копии ----------
  $env:VOXLY_ALLOW_INJECTED = '1'
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9377'
  Remove-Item Env:\VOXLY_TEST_WAV -ErrorAction SilentlyContinue
  Remove-Item Env:\VOXLY_LIVE -ErrorAction SilentlyContinue
  Remove-Item Env:\VOXLY_NO_KEY -ErrorAction SilentlyContinue
  $voxlyProc = Start-Process -FilePath $Exe -PassThru
  [void]$script:StartedProcs.Add($voxlyProc)

  for ($i = 0; $i -lt 80 -and -not $voxlyWs; $i++) {
    Start-Sleep -Milliseconds 500
    try {
      $targets = Invoke-RestMethod -Uri 'http://127.0.0.1:9377/json' -TimeoutSec 2
      $t = $targets | Where-Object { $_.type -eq 'page' -and $_.url -match 'localhost' -and $_.url -notmatch 'overlay' } | Select-Object -First 1
      if ($t) { $voxlyWs = Connect-Cdp $t.webSocketDebuggerUrl }
    } catch {}
  }
  if (-not $voxlyWs) { throw 'Voxly test copy did not open its debug port 9377' }

  $loaded = $false
  for ($i = 0; $i -lt 80; $i++) {
    try {
      $n = Invoke-Js $voxlyWs "api('history',{limit:500}).then(r=>r.items.filter(i=>i.id==$ID1||i.id==$ID2).length)"
      if ($n -eq 2) { $loaded = $true; break }
    } catch {}
    Start-Sleep -Milliseconds 400
  }
  if (-not $loaded) { throw 'Voxly test copy did not load the seeded history items' }
  Write-Host "Voxly test copy is ready (pid $($voxlyProc.Id))"
  try {
    $cfg = Invoke-Js $voxlyWs "api('state').then(s=>'keep_clipboard='+s.settings.keep_clipboard+' continue_text='+s.settings.continue_text+' learn_words='+s.settings.learn_words+' paste_to_start='+s.settings.paste_to_start)"
    Write-Host ("Test copy settings: " + $cfg)
  } catch {}

  # =====================================================================
  #  Блокнот: сначала буфер обмена (4 вида), потом 10+10 вставок
  # =====================================================================
  if (Want 'Notepad') {
    Write-Head 'Notepad'
    $before = Get-TopWindows
    Start-Process notepad.exe | Out-Null
    $np = Wait-NewWindow $before 'notepad' '' 15000
    if (-not $np) {
      Report-Skip 'Notepad' 'window did not open'
    } else {
      [void]$script:OpenedWindows.Add($np)
      Start-Sleep -Milliseconds 1200
      $nh = $np.Hwnd
      if (-not (Focus-Window $nh)) {
        Report-Skip 'Notepad' 'cannot bring the window to the front'
      } else {
        # ---- буфер обмена: текст, HTML, картинка, список из двух файлов ----
        $exp = ''
        $fileA = Join-Path $WorkDir 'file one.txt'
        $fileB = Join-Path $WorkDir 'file two.txt'
        Set-Content -LiteralPath $fileA -Value 'one' -Encoding UTF8
        Set-Content -LiteralPath $fileB -Value 'two' -Encoding UTF8
        $kinds = @(
          @{ Name = 'text';  Set = { [System.Windows.Forms.Clipboard]::SetText('Old clipboard text, проверка ✓') } },
          @{ Name = 'html';  Set = { Set-ClipHtml '<b>Old <i>HTML</i></b> &amp; text' } },
          @{ Name = 'image'; Set = { Set-ClipPng } },
          @{ Name = 'files'; Set = {
              $col = New-Object System.Collections.Specialized.StringCollection
              [void]$col.Add($fileA); [void]$col.Add($fileB)
              [System.Windows.Forms.Clipboard]::SetFileDropList($col)
            } }
        )
        foreach ($k in $kinds) {
          $name = $k.Name
          try {
            [System.Windows.Forms.Clipboard]::Clear()
            & ($k.Set)
            Start-Sleep -Milliseconds 300
            $snapBefore = Get-ClipSnapshot
            if (-not (Focus-Window $nh)) { Report-Result 'Notepad/clip' $name 'Notepad is not in front' $false; continue }
            Paste-Item $voxlyWs $ID1
            $expAfter = $exp + $TEXT1
            $got = Read-Notepad $nh
            $snapAfter = Get-ClipSnapshot
            $diff = @(Compare-Object -ReferenceObject @($snapBefore) -DifferenceObject @($snapAfter) -CaseSensitive)
            $textOk = ($null -ne $got) -and ($got -ceq $expAfter)
            if ($textOk -and $diff.Count -eq 0) {
              Report-Result 'Notepad/clip' $name ("text pasted; clipboard restored: $($snapBefore.Count) formats") $true
              $exp = $expAfter
            } elseif (-not $textOk) {
              $desc = if ($null -eq $got) { 'not readable via UIAutomation' } else { "got $($got.Length) chars: " + ($got -replace "`n", '\n') }
              Report-Result 'Notepad/clip' $name "text was not pasted correctly ($desc; clipboard diff: $($diff.Count); front: $(Foreground-Info))" $false
              if ($null -ne $got -and $got.Length -ge $exp.Length -and $got.StartsWith($exp)) { $exp = $expAfter } else { break }
            } else {
              $short = @($diff | Select-Object -First 4 | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" }) -join ' ; '
              Report-Result 'Notepad/clip' $name "clipboard differs: $short" $false
              $exp = $expAfter
            }
          } catch {
            Report-Result 'Notepad/clip' $name $_.Exception.Message $false
          }
        }
        Close-AppWindow $np

        # ---- 10 + 10 вставок в чистый Блокнот ----
        $before = Get-TopWindows
        Start-Process notepad.exe | Out-Null
        $np = Wait-NewWindow $before 'notepad' '' 15000
        if (-not $np) {
          Report-Skip 'Notepad' 'second window did not open'
        } else {
          [void]$script:OpenedWindows.Add($np)
          Start-Sleep -Milliseconds 1200
          $nh = $np.Hwnd
          $exp = ''
          $aborted = $false
          foreach ($case in @(@{ Id = $ID1; Text = $TEXT1; Name = 'text1' }, @{ Id = $ID2; Text = $TEXT2; Name = 'text2' })) {
            for ($i = 1; $i -le $PerTarget; $i++) {
              $ok = $false; $detail = ''
              if (-not (Focus-Window $nh)) { $detail = 'window is not in front' }
              else {
                try {
                  Paste-Item $voxlyWs $case.Id
                  $exp += $case.Text
                  $got = Read-Notepad $nh
                  if ($null -eq $got) { $detail = 'text is not readable via UI Automation' }
                  elseif ($got -ceq $exp) { $ok = $true; $detail = "$i/$PerTarget exact" }
                  else {
                    $detail = "mismatch: expected $($exp.Length) chars, got $($got.Length); front: $(Foreground-Info); $(Clipboard-Info)"
                    if ($got.Length -le 300) { $detail += ' | got: ' + (($got.ToCharArray() | ForEach-Object { $c = [int]$_; if ($c -lt 32) { "<$c>" } else { [string]$_ } }) -join '') }
                  }
                } catch { $detail = $_.Exception.Message }
              }
              Report-Result 'Notepad' "$($case.Name) #$i" $detail $ok
              if (-not $ok) { $aborted = $true; break }
            }
            if ($aborted) { break }
          }
          Close-AppWindow $np
        }
      }
    }
  }

  # =====================================================================
  #  Консольные окна: PowerShell в conhost и Windows Terminal
  # =====================================================================
  function Test-ConsoleTarget([string]$name, $w, [scriptblock]$close) {
    $h = $w.Hwnd
    $ready = $false
    for ($i = 0; $i -lt 40; $i++) {
      Start-Sleep -Milliseconds 300
      if (-not (Focus-Window $h)) { continue }
      $t = Get-UiaText $h
      if ($t -and ((Normalize-Console $t) -match 'PS ')) { $ready = $true; break }
    }
    if (-not $ready) {
      Report-Skip $name 'console text is not readable via UI Automation'
      & $close
      return
    }
    $aborted = $false
    foreach ($case in @(@{ Id = $ID1; Text = $TEXT1; Name = 'text1' }, @{ Id = $ID2; Text = $TEXT2; Name = 'text2' })) {
      $lines = @($case.Text -split "`n")
      for ($i = 1; $i -le $PerTarget; $i++) {
        $ok = $false; $detail = ''
        if (-not (Focus-Window $h)) { $detail = 'window is not in front' }
        else {
          Key-Press 0x1B # Esc: очистить строку ввода PowerShell (PSReadLine)
          Start-Sleep -Milliseconds 220
          try {
            Paste-Item $voxlyWs $case.Id
            $raw = Get-UiaText $h
            if ($null -eq $raw) { $detail = 'text is not readable' }
            else {
              $norm = Normalize-Console $raw
              $counts = @($lines | ForEach-Object { Get-Occurrences $norm $_ })
              # Windows Terminal перед вставкой нескольких строк сам спрашивает «вставить?»; текста ещё нет — подтверждаем Enter
              if ($name -eq 'Terminal' -and $lines.Count -gt 1 -and @($counts | Where-Object { $_ -ne 0 }).Count -eq 0) {
                Key-Press 0x0D
                Start-Sleep -Milliseconds 700
                $norm = Normalize-Console (Get-UiaText $h)
                # каждую строку PowerShell сразу выполняет и повторяет в ошибке — лишние повторы не наша двойная вставка
                $counts = @($lines | ForEach-Object { [Math]::Min(1, (Get-Occurrences $norm $_)) })
              }
              $bad = @($counts | Where-Object { $_ -ne 1 })
              if ($bad.Count -eq 0 -and ($norm.Contains($case.Text) -or $lines.Count -gt 1)) { $ok = $true; $detail = "$i/$PerTarget exact" }
              else { $detail = 'expected every line once, got line counts: ' + ($counts -join ',') }
            }
          } catch { $detail = $_.Exception.Message }
        }
        Report-Result $name "$($case.Name) #$i" $detail $ok
        if (-not $ok) { $aborted = $true; break }
      }
      if ($aborted) { break }
    }
    & $close
  }

  if (Want 'PowerShell') {
    Write-Head 'PowerShell in conhost'
    $before = Get-TopWindows
    # conhost.exe напрямую: иначе Windows 11 открывает PowerShell в Windows Terminal, а его текст не читается через UI Automation
    $ps = Start-Process conhost.exe -ArgumentList 'powershell.exe', '-NoLogo', '-NoProfile' -PassThru
    [void]$script:StartedProcs.Add($ps)
    $w = Wait-NewWindow $before 'powershell' 'ConsoleWindowClass' 15000
    if (-not $w) { Report-Skip 'PowerShell' 'console window did not open' }
    else {
      [void]$script:OpenedWindows.Add($w)
      Test-ConsoleTarget 'PowerShell' $w { Close-AppWindow $w; Stop-Process -Id $ps.Id -Force -ErrorAction SilentlyContinue }
    }
  }

  if (Want 'Terminal') {
    Write-Head 'Windows Terminal'
    $wt = $null
    try { $wt = (Get-Command wt.exe -ErrorAction Stop).Source } catch { $wt = $null }
    if (-not $wt) { Report-Skip 'Terminal' 'Windows Terminal is not installed' }
    else {
      $before = Get-TopWindows
      try { Start-Process wt.exe -ArgumentList '-w', 'new', 'powershell.exe', '-NoLogo', '-NoProfile' | Out-Null } catch {}
      $w = Wait-NewWindow $before '' 'CASCADIA_HOSTING_WINDOW_CLASS' 15000
      if (-not $w) { Report-Skip 'Terminal' 'new terminal window did not open' }
      else {
        [void]$script:OpenedWindows.Add($w)
        Test-ConsoleTarget 'Terminal' $w { Close-AppWindow $w }
      }
    }
  }

  # =====================================================================
  #  Git Bash (mintty): cat пишет вставленное в файл, файл читаем и сверяем
  # =====================================================================
  if (Want 'mintty') {
    Write-Head 'Git Bash (mintty)'
    $mintty = $null
    foreach ($cand in @(
        (Join-Path $env:ProgramFiles 'Git\usr\bin\mintty.exe'),
        (Join-Path ${env:ProgramFiles(x86)} 'Git\usr\bin\mintty.exe'),
        (Join-Path $env:LOCALAPPDATA 'Programs\Git\usr\bin\mintty.exe'))) {
      if ($cand -and (Test-Path -LiteralPath $cand)) { $mintty = $cand; break }
    }
    if (-not $mintty) { try { $mintty = (Get-Command mintty.exe -ErrorAction Stop).Source } catch { $mintty = $null } }
    if (-not $mintty) { Report-Skip 'mintty' 'Git Bash (mintty) is not installed' }
    else {
      $msysOf = {
        param([string]$winPath)
        $p = $winPath -replace '\\', '/'
        return '/' + $p.Substring(0, 1).ToLower() + $p.Substring(2)
      }
      $startMintty = {
        param([string]$title, [string]$winFile)
        $msys = & $msysOf $winFile
        $before = Get-TopWindows
        Remove-Item -LiteralPath $winFile -ErrorAction SilentlyContinue
        # cat читает строки с терминала и пишет их в файл; > без пробелов, чтобы Start-Process не разорвал аргумент
        $p = Start-Process -FilePath $mintty -ArgumentList @('-t', $title, '-e', '/usr/bin/bash', '--noprofile', '--norc', '-c', "cat>'$msys'") -PassThru
        [void]$script:StartedProcs.Add($p)
        return (Wait-NewWindow $before 'mintty' '' 12000)
      }
      $readLines = {
        param([string]$path)
        if (-not (Test-Path -LiteralPath $path)) { return @() }
        $text = ''
        try {
          $fs = [IO.File]::Open($path, 'Open', 'Read', 'ReadWrite, Delete')
          try { $sr = New-Object IO.StreamReader($fs, [Text.Encoding]::UTF8); $text = $sr.ReadToEnd(); $sr.Dispose() } finally { $fs.Dispose() }
        } catch { return @() }
        $text = $text -replace "`r`n", "`n" -replace "`r", "`n"
        if ($text.EndsWith("`n")) { $text = $text.Substring(0, $text.Length - 1) }
        if ($text -eq '') { return @() }
        return @($text -split "`n")
      }
      $waitLines = {
        param([string]$path, [int]$want, [int]$timeoutMs = 3000)
        $deadline = [DateTime]::UtcNow.AddMilliseconds($timeoutMs)
        $l = @()
        do {
          $l = @(& $readLines $path)
          if ($l.Count -ge $want) { return $l }
          Start-Sleep -Milliseconds 150
        } while ([DateTime]::UtcNow -lt $deadline)
        return $l
      }

      # --- один текст: 10 вставок, после каждой Enter, ждём 10 строк в файле ---
      $fileA = Join-Path $WorkDir 'mintty_one.txt'
      $w = & $startMintty 'Voxly-Paste-A' $fileA
      if (-not $w) { Report-Skip 'mintty' 'mintty window did not open' }
      else {
        [void]$script:OpenedWindows.Add($w)
        $aborted = $false
        Start-Sleep -Milliseconds 900
        for ($i = 1; $i -le $PerTarget; $i++) {
          $ok = $false; $detail = ''
          if (-not (Focus-Window $w.Hwnd)) { $detail = 'window is not in front' }
          else {
            try {
              Paste-Item $voxlyWs $ID1
              Start-Sleep -Milliseconds 500
              Key-Press 0x0D # Enter: cat получает строку и пишет её в файл
              $lines = @(& $waitLines $fileA $i 3000)
              $wrong = @($lines | Where-Object { $_ -cne $TEXT1 })
              if ($lines.Count -eq $i -and $wrong.Count -eq 0) { $ok = $true; $detail = "$i/$PerTarget exact" }
              else { $detail = "expected $i lines, got $($lines.Count); wrong lines: $($wrong.Count); file: " + (($lines | Select-Object -First 4 | ForEach-Object { '[' + $_ + ']' }) -join '') }
            } catch { $detail = $_.Exception.Message }
          }
          Report-Result 'mintty' "text1 #$i" $detail $ok
          if (-not $ok) { $aborted = $true; break }
        }
        Close-AppWindow $w
        if ($aborted) { Write-Host '  mintty text1 failed; text2 skipped' -ForegroundColor Yellow }
      }

      # --- три строки: 10 вставок, после каждой Enter, ждём 30 строк ---
      $fileB = Join-Path $WorkDir 'mintty_three.txt'
      $w = & $startMintty 'Voxly-Paste-B' $fileB
      if (-not $w) { Report-Skip 'mintty' 'second mintty window did not open' }
      else {
        [void]$script:OpenedWindows.Add($w)
        $aborted = $false
        $wantLines = @($TEXT2 -split "`n")
        Start-Sleep -Milliseconds 900
        for ($i = 1; $i -le $PerTarget; $i++) {
          $ok = $false; $detail = ''
          if (-not (Focus-Window $w.Hwnd)) { $detail = 'window is not in front' }
          else {
            try {
              Paste-Item $voxlyWs $ID2
              Start-Sleep -Milliseconds 500
              Key-Press 0x0D
              $need = $wantLines.Count * $i
              $lines = @(& $waitLines $fileB $need 3000)
              $good = $lines.Count -eq $need
              if ($good) {
                for ($k = 0; $k -lt $lines.Count; $k++) {
                  if ($lines[$k] -cne $wantLines[$k % $wantLines.Count]) { $good = $false; break }
                }
              }
              if ($good) { $ok = $true; $detail = "$i/$PerTarget exact ($need lines)" }
              else { $detail = "expected $need lines in groups of $($wantLines.Count), got $($lines.Count); file: " + (($lines | Select-Object -First 5 | ForEach-Object { '[' + $_ + ']' }) -join '') }
            } catch { $detail = $_.Exception.Message }
          }
          Report-Result 'mintty' "text2 #$i" $detail $ok
          if (-not $ok) { $aborted = $true; break }
        }
        Close-AppWindow $w
      }
    }
  }

  # =====================================================================
  #  Edge: локальная страница с textarea и contenteditable (через CDP)
  # =====================================================================
  if (Want 'Edge') {
    Write-Head 'Edge (textarea + contenteditable)'
    $edge = $null
    foreach ($cand in @(
        (Join-Path ${env:ProgramFiles(x86)} 'Microsoft\Edge\Application\msedge.exe'),
        (Join-Path $env:ProgramFiles 'Microsoft\Edge\Application\msedge.exe'))) {
      if ($cand -and (Test-Path -LiteralPath $cand)) { $edge = $cand; break }
    }
    if (-not $edge) { Report-Skip 'Edge' 'Microsoft Edge is not installed' }
    else {
      $edgeDir = Join-Path $WorkDir 'edge-profile'
      New-Item -ItemType Directory -Force -Path $edgeDir | Out-Null
      $html = Join-Path $WorkDir 'paste_test.html'
      $page = @'
<!doctype html>
<html><head><meta charset="utf-8"><title>Voxly paste matrix</title>
<style>
  body { font: 16px "Segoe UI", sans-serif; margin: 20px; }
  textarea { width: 100%; height: 220px; font-size: 16px; box-sizing: border-box; }
  #ce { min-height: 160px; border: 1px solid #888; padding: 8px; white-space: pre-wrap; margin-top: 16px; font-size: 16px; }
</style></head>
<body>
  <textarea id="ta" autofocus></textarea>
  <div id="ce" contenteditable="true"></div>
</body></html>
'@
      Write-Utf8NoBom $html $page
      $fileUrl = 'file:///' + ($html -replace '\\', '/')
      $before = Get-TopWindows
      $edgeArgs = @(
        '--new-window',
        "--user-data-dir=`"$edgeDir`"",
        "--remote-debugging-port=$edgePort",
        '--no-first-run', '--no-default-browser-check', '--disable-sync',
        '--disable-features=msEdgeFirstRunExperience,msEdgeSidebarV2',
        "`"$fileUrl`""
      )
      $ep = Start-Process -FilePath $edge -ArgumentList $edgeArgs -PassThru
      [void]$script:StartedProcs.Add($ep)
      $edgeTarget = $null
      for ($i = 0; $i -lt 50 -and -not $edgeTarget; $i++) {
        Start-Sleep -Milliseconds 500
        try {
          $tl = Invoke-RestMethod -Uri "http://127.0.0.1:$edgePort/json" -TimeoutSec 2
          $edgeTarget = $tl | Where-Object { $_.type -eq 'page' -and $_.url -match 'paste_test\.html' } | Select-Object -First 1
        } catch {}
      }
      if (-not $edgeTarget) { Report-Skip 'Edge' 'page did not open on the debug port' }
      else {
        $edgeWs = Connect-Cdp $edgeTarget.webSocketDebuggerUrl
        $ew = Wait-NewWindow $before 'msedge' 'Chrome_WidgetWin' 15000
        if (-not $ew) { Report-Skip 'Edge' 'Edge window did not open' }
        else {
          [void]$script:OpenedWindows.Add($ew)
          $eh = $ew.Hwnd
          Start-Sleep -Milliseconds 500
          [void](Invoke-Js $edgeWs "document.getElementById('ta').value='';document.getElementById('ce').innerHTML='';1")

          # --- textarea: 10 text1 + 10 text2 подряд, точное сравнение накопленного ---
          [void](Invoke-Js $edgeWs "document.getElementById('ta').focus();1")
          $exp = ''
          $aborted = $false
          foreach ($case in @(@{ Id = $ID1; Text = $TEXT1; Name = 'text1' }, @{ Id = $ID2; Text = $TEXT2; Name = 'text2' })) {
            for ($i = 1; $i -le $PerTarget; $i++) {
              $ok = $false; $detail = ''
              if (-not (Focus-Window $eh)) { $detail = 'window is not in front' }
              else {
                try {
                  Paste-Item $voxlyWs $case.Id
                  $exp += $case.Text
                  $got = [string](Invoke-Js $edgeWs "document.getElementById('ta').value")
                  $got = Normalize-Text $got
                  if ($got -ceq $exp) { $ok = $true; $detail = "$i/$PerTarget exact" }
                  else { $detail = "textarea mismatch: expected $($exp.Length) chars, got $($got.Length): " + (($got.ToCharArray() | ForEach-Object { $c = [int]$_; if ($c -lt 32 -or $c -eq 32 -or $c -gt 126) { '<' + $c.ToString('x') + '>' } else { [string]$_ } }) -join '') + "; front: $(Foreground-Info); $(Clipboard-Info)" }
                } catch { $detail = $_.Exception.Message }
              }
              Report-Result 'Edge/textarea' "$($case.Name) #$i" $detail $ok
              if (-not $ok) { $aborted = $true; break }
            }
            if ($aborted) { break }
          }

          # --- contenteditable: курсор в конец, 10 text1 + 10 text2 ---
          [void](Invoke-Js $edgeWs "(()=>{const ce=document.getElementById('ce');document.getElementById('ta').blur();ce.focus();const r=document.createRange();r.selectNodeContents(ce);r.collapse(false);const s=getSelection();s.removeAllRanges();s.addRange(r);return 1})()")
          $exp = ''
          $aborted = $false
          foreach ($case in @(@{ Id = $ID1; Text = $TEXT1; Name = 'text1' }, @{ Id = $ID2; Text = $TEXT2; Name = 'text2' })) {
            for ($i = 1; $i -le $PerTarget; $i++) {
              $ok = $false; $detail = ''
              if (-not (Focus-Window $eh)) { $detail = 'window is not in front' }
              else {
                try {
                  Paste-Item $voxlyWs $case.Id
                  $exp += $case.Text
                  $got = [string](Invoke-Js $edgeWs "document.getElementById('ce').innerText")
                  $got = Normalize-Text $got
                  if ($got -ceq $exp) { $ok = $true; $detail = "$i/$PerTarget exact" }
                  else { $detail = "contenteditable mismatch: expected $($exp.Length) chars, got $($got.Length): " + (($got.ToCharArray() | ForEach-Object { $c = [int]$_; if ($c -lt 32) { "<$c>" } else { [string]$_ } }) -join '') + "; front: $(Foreground-Info); $(Clipboard-Info)" }
                } catch { $detail = $_.Exception.Message }
              }
              Report-Result 'Edge/contentedit' "$($case.Name) #$i" $detail $ok
              if (-not $ok) { $aborted = $true; break }
            }
            if ($aborted) { break }
          }

          # закрыть только это окно Edge (профиль свой, временный)
          Close-AppWindow $ew
          try { Invoke-Cdp $edgeWs 'Browser.close' | Out-Null } catch {}
        }
      }
    }
  }
}
catch {
  Write-Host ("Ошибка проверки: " + $_.Exception.Message) -ForegroundColor Red
  $script:Fail++
  [void]$script:Failures.Add('run: ' + $_.Exception.Message)
}
finally {
  # ---------- закрыть только своё ----------
  if ($edgeWs) { try { $edgeWs.Dispose() } catch {} }
  foreach ($w in $script:OpenedWindows) {
    try { Close-AppWindow $w } catch {}
  }
  if ($edgeDir) {
    try {
      Get-CimInstance Win32_Process -Filter "Name='msedge.exe'" -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandLine -and ($_.CommandLine -like "*$edgeDir*") } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    } catch {}
    Start-Sleep -Milliseconds 600
  }
  if ($voxlyWs) { try { $voxlyWs.Dispose() } catch {} }
  foreach ($p in $script:StartedProcs) {
    try { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } } catch {}
  }
  # ---------- вернуть прежние настройки и историю тестовой копии ----------
  try {
    if ($hadSettings) { Copy-Item -LiteralPath (Join-Path $BackupDir 'settings.json') -Destination $settingsPath -Force }
    else { Remove-Item -LiteralPath $settingsPath -ErrorAction SilentlyContinue }
    if ($hadHistory) { Copy-Item -LiteralPath (Join-Path $BackupDir 'history.json') -Destination $historyPath -Force }
    else { Remove-Item -LiteralPath $historyPath -ErrorAction SilentlyContinue }
  } catch {}
  Start-Sleep -Milliseconds 300
  try { Remove-Item -LiteralPath $WorkDir -Recurse -Force -ErrorAction SilentlyContinue } catch {}
}

# =====================================================================
#  Итог
# =====================================================================
Write-Host ''
Write-Host ("Итог: PASS {0}, FAIL {1}, SKIP {2}" -f $script:Pass, $script:Fail, $script:Skip)
if ($script:Failures.Count -gt 0) {
  Write-Host 'Ошибки:' -ForegroundColor Red
  foreach ($f in $script:Failures) { Write-Host ("  - " + $f) -ForegroundColor Red }
}
if ($script:Fail -gt 0) { exit 1 }
exit 0
