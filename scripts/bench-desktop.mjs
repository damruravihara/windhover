import { execFileSync } from "node:child_process";
import path from "node:path";

function median(samples) {
  return Math.round(samples.sort((a, b) => a - b)[Math.floor(samples.length / 2)]);
}

function measureIdle(pid) {
  // Use built-in Windows counters and include only this window's WebView2 tree.
  const counters = String.raw`
    $ErrorActionPreference = "Stop"
    $ids = @([int]$env:WINDHOVER_BENCH_PID)
    $webviews = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'"
    do {
      $next = @($webviews | Where-Object {
        $_.ParentProcessId -in $ids -and $_.ProcessId -notin $ids
      } | ForEach-Object { $_.ProcessId })
      $ids += $next
    } while ($next.Count)
    if ($ids.Count -eq 1) { throw "WebView2 processes were not found. Run the benchmark again." }
    $memory = @(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process |
      Where-Object { $_.IDProcess -in $ids })
    if ($memory.Count -ne $ids.Count) { throw "Incomplete memory sample. Run the benchmark again." }
    $private = ($memory | Measure-Object WorkingSetPrivate -Sum).Sum
    $before = (Get-Process -Id $ids | Measure-Object CPU -Sum).Sum
    $watch = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds 15
    $after = (Get-Process -Id $ids | Measure-Object CPU -Sum).Sum
    $capacity = $watch.Elapsed.TotalSeconds * [Environment]::ProcessorCount
    [pscustomobject]@{
      processes = $ids.Count
      idleCpuPercent = [Math]::Round(100 * ($after - $before) / $capacity, 3)
      privateWorkingSetMiB = [Math]::Round($private / 1MB, 1)
    } | ConvertTo-Json
  `;
  return JSON.parse(execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", counters], {
    env: { ...process.env, WINDHOVER_BENCH_PID: String(pid) },
    encoding: "utf8",
  }));
}

export async function benchDesktop(page, pid, dataDir) {
  const seeder = path.resolve("src-tauri/target/release/examples/mailbench.exe");
  execFileSync(seeder, ["--desktop"], { cwd: dataDir, stdio: "inherit" });
  const start = performance.now();
  await page.reload();
  await page.locator(".message-header h1").waitFor();
  const inboxReloadMs = Math.round(performance.now() - start);

  // Let the initial sync error for the offline fixture and its toast settle.
  await page.waitForTimeout(9000);
  const idle = measureIdle(pid);

  const open = [];
  for (let i = 2; i <= 16; i++) {
    const subject = "Roadmap review note " + i;
    const started = performance.now();
    await page.locator(".mail-row").filter({ has: page.getByText(subject, { exact: true }) })
      .locator(".mail-open").click();
    await page.waitForFunction(
      (wanted) => document.querySelector(".message-header h1")?.textContent === wanted,
      subject,
    );
    open.push(performance.now() - started);
  }
  const search = [];
  for (let i = 12001; i <= 12005; i++) {
    const started = performance.now();
    await page.locator("#mail-search").fill("windhoveritem" + i);
    // Sample on animation frames. Locator retries can round a short search
    // up to the next polling interval and hide changes to the typing delay.
    await page.waitForFunction(
      (wanted) => document.querySelector(".mail-row .subject-text")?.textContent === wanted,
      "Roadmap review note " + i,
    );
    search.push(performance.now() - started);
  }
  console.log(JSON.stringify({
    theme: await page.locator("html").getAttribute("data-theme-id"),
    ...idle,
    inboxReloadMs,
    medianClickToHeadingMs: median(open),
    medianSearchToRowMs: median(search),
  }, null, 2));
}
