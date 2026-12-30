import { execFileSync } from "node:child_process";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { saveReport } from "./bench-checks.mjs";

function median(samples) {
  return Math.round(samples.sort((a, b) => a - b)[Math.floor(samples.length / 2)]);
}

function measureIdle(pid, minimized = false) {
  // Use built-in Windows counters and include only this window's WebView2 tree.
  const counters = String.raw`
    $ErrorActionPreference = "Stop"
    $ids = @([int]$env:WINDHOVER_BENCH_PID)
    Add-Type -Name BenchWindow -Namespace Windhover -MemberDefinition @'
      [System.Runtime.InteropServices.DllImport("user32.dll")]
      public static extern bool IsIconic(System.IntPtr handle);
      [System.Runtime.InteropServices.DllImport("user32.dll")]
      public static extern bool IsWindowVisible(System.IntPtr handle);
      [System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
      public static extern System.IntPtr FindWindowEx(System.IntPtr parent, System.IntPtr after, string name, string title);
      [System.Runtime.InteropServices.DllImport("user32.dll")]
      public static extern bool ShowWindowAsync(System.IntPtr handle, int command);
      [System.Runtime.InteropServices.DllImport("user32.dll")]
      public static extern uint GetWindowThreadProcessId(System.IntPtr handle, out uint process);
'@
    # Not MainWindowHandle: that is whichever window is on top, and once the
    # app is minimized it can be a helper window of the same process.
    $window = [IntPtr]::Zero
    do {
      $window = [Windhover.BenchWindow]::FindWindowEx([IntPtr]::Zero, $window, "Tauri Window", [NullString]::Value)
      $owner = [uint32]0
      [void][Windhover.BenchWindow]::GetWindowThreadProcessId($window, [ref]$owner)
    } while ($window -ne [IntPtr]::Zero -and $owner -ne $ids[0])
    if ($window -eq [IntPtr]::Zero) { throw "The Windhover window was not found." }
    $minimized = $env:WINDHOVER_MINIMIZED -eq "1"
    # CDP focus emulation can keep document.hidden false while the child is hidden.
    $child = [Windhover.BenchWindow]::FindWindowEx($window, [IntPtr]::Zero, "WRY_WEBVIEW", $null)
    function Assert-WindowState($when) {
      if ([Windhover.BenchWindow]::IsIconic($window) -ne $minimized) {
        throw "Window state changed $when. Leave Windhover untouched during the benchmark."
      }
      if ($child -eq [IntPtr]::Zero -or [Windhover.BenchWindow]::IsWindowVisible($child) -eq $minimized) {
        throw "The native WebView visibility did not follow the window."
      }
    }
    Assert-WindowState "before measuring"
    $webviews = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'"
    do {
      $next = @($webviews | Where-Object {
        $_.ParentProcessId -in $ids -and $_.ProcessId -notin $ids
      } | ForEach-Object { $_.ProcessId })
      $ids += $next
    } while ($next.Count)
    if ($ids.Count -eq 1) { throw "WebView2 processes were not found. Run the benchmark again." }
    function Measure-PrivateMemory {
      $memory = @(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process |
        Where-Object { $_.IDProcess -in $ids })
      if ($memory.Count -ne $ids.Count) { throw "Incomplete memory sample. Run the benchmark again." }
      $total = ($memory | Measure-Object WorkingSetPrivate -Sum).Sum
      $app = ($memory | Where-Object { $_.IDProcess -eq $ids[0] }).WorkingSetPrivate
      [pscustomobject]@{
        total = [Math]::Round($total / 1MB, 1)
        app = [Math]::Round($app / 1MB, 1)
        webview = [Math]::Round(($total - $app) / 1MB, 1)
      }
    }
    $initial = Measure-PrivateMemory
    $before = (Get-Process -Id $ids | Measure-Object CPU -Sum).Sum
    $watch = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds 15
    $after = (Get-Process -Id $ids | Measure-Object CPU -Sum).Sum
    $capacity = $watch.Elapsed.TotalSeconds * [Environment]::ProcessorCount
    Assert-WindowState "during the CPU sample"
    if ($minimized) {
      # WebView2 trims its processes about 30 seconds after the low memory
      # request. Sampling before that measures the timing, not the app.
      Start-Sleep -Seconds 25
      $settled = Measure-PrivateMemory
      Assert-WindowState "while memory settled"
      [void][Windhover.BenchWindow]::ShowWindowAsync($window, 9)
      $restore = [Diagnostics.Stopwatch]::StartNew()
      while ([Windhover.BenchWindow]::IsIconic($window) -or ![Windhover.BenchWindow]::IsWindowVisible($child)) {
        if ($restore.Elapsed.TotalSeconds -gt 10) { throw "The WebView did not return after restore." }
        Start-Sleep -Milliseconds 10
      }
    }
    [pscustomobject]@{
      processes = $ids.Count
      idleCpuPercent = [Math]::Round(100 * ($after - $before) / $capacity, 3)
      initial = $initial
      settled = $settled
    } | ConvertTo-Json
  `;
  return JSON.parse(execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", counters], {
    env: { ...process.env, WINDHOVER_BENCH_PID: String(pid), WINDHOVER_MINIMIZED: minimized ? "1" : "0" },
    encoding: "utf8",
  }));
}

async function openMessage(page, index) {
  const subject = "Roadmap review note " + index;
  const started = performance.now();
  await page.locator(".mail-row").filter({ has: page.getByText(subject, { exact: true }) })
    .locator(".mail-open").click();
  await page.waitForFunction(
    (wanted) => document.querySelector(".message-header h1")?.textContent === wanted,
    subject,
  );
  return performance.now() - started;
}

async function measureDetached(page, pid, withoutDebugger) {
  // Playwright emulates focus over CDP. Check a real hidden-page timer
  // without including reconnection overhead in the first-open timings.
  const heading = await page.locator(".message-header h1").textContent();
  await page.evaluate(() => {
    setTimeout(() => { window.hiddenAtTimer = document.hidden; }, 10_000);
  });
  await page.getByRole("button", { name: "Minimize window" }).click();
  const { page: restored, result } = await withoutDebugger(async () => {
    await sleep(9000);
    return measureIdle(pid, true);
  });
  await restored.waitForFunction(() => !document.hidden);
  if (!(await restored.evaluate(() => window.hiddenAtTimer))) {
    throw new Error("The mailbox timer did not run on a hidden page while disconnected.");
  }
  if ((await restored.locator(".message-header h1").textContent()) !== heading) {
    throw new Error("The selected message changed while disconnected.");
  }
  return result;
}

export async function benchDesktop(page, pid, dataDir, freshProfileSignInMs, withoutDebugger) {
  const seeder = path.resolve("src-tauri/target/release/examples/mailbench.exe");
  const seeded = execFileSync(seeder, ["--desktop"], { cwd: dataDir, encoding: "utf8" });
  const messages = Number(seeded.match(/Seeded (\d+) generated messages/)?.[1]);
  if (messages !== 100000) throw new Error("Rebuild mailbench for the 100,000-message fixture.");
  console.log(seeded.trim());
  const start = performance.now();
  await page.reload();
  await page.locator(".message-header h1").waitFor();
  const inboxReloadMs = Math.round(performance.now() - start);

  // Let the initial sync error for the offline fixture and its toast settle.
  await page.waitForTimeout(9000);
  const idle = measureIdle(pid);
  // The first sample includes 15 seconds of CPU observation. Allow the
  // visible inbox to settle past the idle timeout before sampling again.
  await page.waitForTimeout(15000);
  const settled = measureIdle(pid);
  const firstOpenAfterIdleMs = Math.round(await openMessage(page, 2));
  await openMessage(page, 1);
  // Minimize with the original message selected.
  const heading = await page.locator(".message-header h1").textContent();
  await page.getByRole("button", { name: "Minimize window" }).click();
  await page.waitForTimeout(9000);
  const minimized = measureIdle(pid, true);
  await page.waitForFunction(() => !document.hidden);
  if ((await page.locator(".message-header h1").textContent()) !== heading) {
    throw new Error("The selected message changed while minimized.");
  }

  const open = [];
  for (let i = 2; i <= 16; i++) {
    open.push(await openMessage(page, i));
  }
  const search = [];
  for (let i = 90001; i <= 90005; i++) {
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
  const theme = await page.locator("html").getAttribute("data-theme-id");
  await page.locator("#mail-search").fill("");
  await openMessage(page, 1);
  const detached = await measureDetached(page, pid, withoutDebugger);
  saveReport({
    suite: "desktop",
    profile: "release",
    messages,
    freshProfileSignInMs,
    minimizedIdleCpuPercent: minimized.idleCpuPercent,
    minimizedPrivateWorkingSetMiB: minimized.initial.total,
    theme,
    detachedMinimizedIdlePrivateWorkingSetMiB: detached.settled.total,
    detachedMinimizedIdleCpuPercent: detached.idleCpuPercent,
    detachedMinimizedMemoryMiB: { initial: detached.initial, settled: detached.settled },
    minimizedIdlePrivateWorkingSetMiB: minimized.settled.total,
    minimizedMemoryMiB: { initial: minimized.initial, settled: minimized.settled },
    processes: idle.processes,
    idleCpuPercent: idle.idleCpuPercent,
    privateWorkingSetMiB: idle.initial.total,
    inboxReloadMs,
    visibleIdlePrivateWorkingSetMiB: settled.initial.total,
    visibleIdleCpuPercent: settled.idleCpuPercent,
    firstOpenAfterIdleMs,
    firstOpenAfterRestoreMs: Math.round(open[0]),
    medianClickToHeadingMs: median(open),
    medianSearchToRowMs: median(search),
  });
}
