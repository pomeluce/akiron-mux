//! Windows-native visual document renderers: built-in WinRT `Windows.Data.Pdf` and
//! headless MS Office / WPS Office COM automation (`#39`).

#[cfg(target_os = "windows")]
use std::fs;
#[cfg(target_os = "windows")]
use std::path::{Path, PathBuf};
#[cfg(target_os = "windows")]
use std::time::Duration;

#[cfg(target_os = "windows")]
use super::visual::{has_png_files, run_with_timeout, MAX_RENDERED_PAGES};

#[cfg(target_os = "windows")]
pub(super) fn render_pdf_winrt(pdf_path: &Path, out_dir: &Path, timeout: Duration) -> Option<u32>
{
    let script = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Data.Pdf.PdfDocument, Windows.Data.Pdf, ContentType=WindowsRuntime]
$null = [Windows.Storage.StorageFile, Windows.Storage, ContentType=WindowsRuntime]
$null = [Windows.Storage.Streams.InMemoryRandomAccessStream, Windows.Storage.Streams, ContentType=WindowsRuntime]
$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
$asTaskAction = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncAction' })[0]
function AwaitOp($op, $t) { $t2 = $asTaskGeneric.MakeGenericMethod($t).Invoke($null, @($op)); $t2.Wait(); return $t2.Result }
function AwaitAct($act) { $t2 = $asTaskAction.Invoke($null, @($act)); $t2.Wait() }
$sf = AwaitOp ([Windows.Storage.StorageFile]::GetFileFromPathAsync($env:AKMUX_PDF_SRC)) ([Windows.Storage.StorageFile])
$doc = AwaitOp ([Windows.Data.Pdf.PdfDocument]::LoadFromFileAsync($sf)) ([Windows.Data.Pdf.PdfDocument])
$total = [int]$doc.PageCount
$limit = [Math]::Min($total, [int]$env:AKMUX_PDF_MAX)
for ($i = 0; $i -lt $limit; $i++) {
  $page = $doc.GetPage([uint32]$i)
  $opts = New-Object Windows.Data.Pdf.PdfPageRenderOptions
  $opts.DestinationWidth = [uint32]([Math]::Max(900, [Math]::Min(1600, $page.Size.Width * 2.0)))
  $stream = New-Object Windows.Storage.Streams.InMemoryRandomAccessStream
  AwaitAct ($page.RenderToStreamAsync($stream, $opts))
  $stream.Seek(0)
  $netStream = [System.IO.WindowsRuntimeStreamExtensions]::AsStreamForRead($stream)
  $outFile = Join-Path $env:AKMUX_PDF_OUT ("page-{0:D3}.png" -f ($i + 1))
  $fs = [System.IO.File]::Create($outFile)
  $netStream.CopyTo($fs)
  $fs.Close(); $netStream.Close(); $stream.Dispose(); $page.Dispose()
}
Set-Content -Path (Join-Path $env:AKMUX_PDF_OUT 'total.txt') -Value $total
"#;
    let mut cmd = crate::process_util::std_background_command("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("AKMUX_PDF_SRC", pdf_path)
        .env("AKMUX_PDF_OUT", out_dir)
        .env("AKMUX_PDF_MAX", MAX_RENDERED_PAGES.to_string());
    if run_with_timeout(&mut cmd, timeout) && has_png_files(out_dir) {
        let total = fs::read_to_string(out_dir.join("total.txt")).ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(1);
        let _ = fs::remove_file(out_dir.join("total.txt"));
        return Some(total);
    }
    None
}

#[cfg(target_os = "windows")]
pub(super) fn convert_office_via_windows_com(src_path: &Path, fmt: &str, pdf_dir: &Path, timeout: Duration) -> Option<(String, PathBuf)>
{
    let out_pdf = pdf_dir.join("converted.pdf");
    let kind = match fmt {
        "docx" | "doc" | "odt" | "rtf" => "word",
        "xlsx" | "xls" | "ods" => "excel",
        "pptx" | "ppt" | "odp" => "ppt",
        _ => return None,
    };
    let script = r#"
$ErrorActionPreference = 'Stop'
$src = $env:AKMUX_OFFICE_SRC
$dst = $env:AKMUX_OFFICE_DST
$kind = $env:AKMUX_OFFICE_KIND
$engine = ''
if ($kind -eq 'word') {
  foreach ($pair in @(@('Word.Application','MS Office'), @('KWPS.Application','WPS Office'))) {
    try {
      $app = New-Object -ComObject $pair[0]
      $app.Visible = $false
      $doc = $app.Documents.Open($src, $false, $true)
      $doc.ExportAsFixedFormat($dst, 17)
      $doc.Close($false); $app.Quit(); $engine = $pair[1]; break
    } catch {}
  }
} elseif ($kind -eq 'excel') {
  foreach ($pair in @(@('Excel.Application','MS Office'), @('KET.Application','WPS Office'))) {
    try {
      $app = New-Object -ComObject $pair[0]
      $app.Visible = $false; $app.DisplayAlerts = $false
      $wb = $app.Workbooks.Open($src, 0, $true)
      $wb.ExportAsFixedFormat(0, $dst)
      $wb.Close($false); $app.Quit(); $engine = $pair[1]; break
    } catch {}
  }
} elseif ($kind -eq 'ppt') {
  foreach ($pair in @(@('PowerPoint.Application','MS Office'), @('KWPP.Application','WPS Office'))) {
    try {
      $app = New-Object -ComObject $pair[0]
      $pres = $app.Presentations.Open($src, -1, 0, 0)
      $pres.SaveAs($dst, 32)
      $pres.Close(); $app.Quit(); $engine = $pair[1]; break
    } catch {}
  }
}
if ($engine -ne '') { Set-Content -Path (Join-Path (Split-Path $dst) 'engine.txt') -Value $engine }
"#;
    let mut cmd = crate::process_util::std_background_command("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("AKMUX_OFFICE_SRC", src_path)
        .env("AKMUX_OFFICE_DST", &out_pdf)
        .env("AKMUX_OFFICE_KIND", kind);
    if run_with_timeout(&mut cmd, timeout) && out_pdf.is_file() {
        let engine = fs::read_to_string(pdf_dir.join("engine.txt"))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Office".into());
        return Some((engine, out_pdf));
    }
    None
}
