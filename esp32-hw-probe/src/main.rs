//! No current investigation: this is the starting point for the next one.
//!
//! It connects to the printer over MQTT, asks for a full status report, logs `gcode_state` as
//! telemetry arrives, and disconnects. It starts nothing and changes no setting. To investigate
//! something, replace the body of `run` and this comment.
//!
//! **Running it.** Set `PROBE_ACCESS_CODE` in `.env`, then:
//!
//! ```sh
//! cd esp32-hw-probe && ./run-probe.sh <issue>-test1.log
//! ```
//!
//! `run-probe.sh` stops at the closing banner (40 or more `=`), `STOPPED: set ` or `FAIL setup`,
//! so keep those texts.
//!
//! Prior investigations are recoverable via `git log -- esp32-hw-probe/src/main.rs`. The last was
//! #770: a P1S `project_file` start with fields removed.

use core::time::Duration;
use std::time::Instant;

use bambino::client::PrinterClient;
use bambino::io::esp_idf::{
    EspIdfRawStreamFactory, EspIdfTcpStream, EspIdfTimer, EspIdfTlsConnector,
};
use bambino::io::TimerProvider;
use bambino::PrinterIdentity;
use embassy_futures::select::{select, Either};

use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::task::block_on;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::sys;
use esp_idf_svc::wifi::{AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi};

const WIFI_SSID: &str = env!("PROBE_WIFI_SSID");
const WIFI_PASS: &str = env!("PROBE_WIFI_PASS");
const PRINTER_IP: &str = env!("PROBE_PRINTER_IP");
const PRINTER_SERIAL: &str = env!("PROBE_SERIAL");
const ACCESS_CODE: Option<&str> = option_env!("PROBE_ACCESS_CODE");

/// A telemetry read ends after this long with no event, or after `DRAIN_CAP` in all.
const QUIET: Duration = Duration::from_secs(3);
const DRAIN_CAP: Duration = Duration::from_secs(20);
/// The client runs on its own thread: the main task's 8 KB stack (`sdkconfig.defaults`) is too
/// small for a `PrinterClient` (`.claude/rules/io-esp-idf.md`). The run future itself is boxed.
const WORKER_STACK: usize = 48 * 1024;

type Client =
    PrinterClient<EspIdfTcpStream, EspIdfTlsConnector, EspIdfRawStreamFactory, EspIdfTimer>;

fn heap(label: &str) {
    // SAFETY: plain reads of the allocator's counters.
    let (free, largest) = unsafe {
        (
            sys::esp_get_free_heap_size(),
            sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT),
        )
    };
    log::info!("heap {label}: free {free} B, largest block {largest} B");
}

/// The investigation: each `results` line is repeated in the summary at the end.
async fn run(access_code: &str, results: &mut Vec<(String, String)>) -> Result<(), String> {
    let timer = EspIdfTimer::new().map_err(|e| format!("timer: {e:?}"))?;
    let client_timer = EspIdfTimer::new().map_err(|e| format!("timer: {e:?}"))?;
    let identity = PrinterIdentity::new(PRINTER_IP, PRINTER_SERIAL, access_code);
    log::info!("model resolved from the serial: {:?}", identity.model);
    let mut printer: Client = PrinterClient::new(
        EspIdfTlsConnector::unverified(),
        EspIdfRawStreamFactory,
        identity,
    )
    .with_timer(client_timer);

    heap("before MQTT connect");
    printer
        .connect_mqtt()
        .await
        .map_err(|e| format!("connect_mqtt: {e:?}"))?;
    printer
        .request_pushall()
        .await
        .map_err(|e| format!("request_pushall: {e:?}"))?;

    let mut state = None;
    let started = Instant::now();
    while started.elapsed() < DRAIN_CAP {
        let read = select(
            Box::pin(printer.poll_telemetry()),
            Box::pin(timer.sleep(QUIET)),
        )
        .await;
        let event = match read {
            Either::First(Ok(event)) => event,
            Either::First(Err(bambino::Error::Network(bambino::io::SocketError::TimedOut))) => {
                continue;
            }
            Either::First(Err(e)) => return Err(format!("poll_telemetry failed: {e:?}")),
            Either::Second(_) => break,
        };
        let reported = event
            .report()
            .and_then(|r| r.print.as_deref())
            .and_then(|p| p.gcode_state.clone());
        if reported.is_some() && reported != state {
            log::info!("gcode_state: {reported:?}");
            state = reported;
        }
    }
    results.push((String::from("gcode_state"), format!("{state:?}")));

    heap("at the end");
    printer.disconnect_mqtt().await;
    Ok(())
}

fn main() {
    sys::link_patches();
    let _logger = esp_idf_svc::log::init_from_esp_idf();

    log::info!("esp32-hw-probe: no current investigation");

    let Some(access_code) = ACCESS_CODE else {
        log::error!("STOPPED: set PROBE_ACCESS_CODE in esp32-hw-probe/.env, rebuild and flash.");
        park();
    };

    let peripherals = Peripherals::take().unwrap_or_else(|e| fail_setup("Peripherals", e));
    let sysloop = EspSystemEventLoop::take().unwrap_or_else(|e| fail_setup("event loop", e));
    let nvs_part = EspDefaultNvsPartition::take().unwrap_or_else(|e| fail_setup("NVS", e));
    // Held for the whole run: dropping it tears down Wi-Fi.
    let _wifi = match connect_wifi(peripherals.modem, sysloop, nvs_part) {
        Ok(wifi) => wifi,
        Err(e) => fail_setup("Wi-Fi", e),
    };
    heap("after Wi-Fi");

    let worker = std::thread::Builder::new()
        .stack_size(WORKER_STACK)
        .spawn(move || {
            let mut results = Vec::new();
            if let Err(e) = block_on(Box::pin(run(access_code, &mut results))) {
                log::error!("STOPPED: {e}");
                results.push((String::from("STOPPED"), e));
            }
            results
        });
    let results = match worker.map(|handle| handle.join()) {
        Ok(Ok(results)) => results,
        Ok(Err(_)) => vec![(String::from("worker"), String::from("PANICKED"))],
        Err(e) => vec![(String::from("worker"), format!("could not start: {e}"))],
    };

    log::info!("==================== esp32-hw-probe results ====================");
    for (step, result) in &results {
        log::info!("  {step}: {result}");
    }
    log::info!("=================================================================");
    park();
}

fn connect_wifi(
    modem: esp_idf_svc::hal::modem::Modem<'static>,
    sysloop: EspSystemEventLoop,
    nvs: EspDefaultNvsPartition,
) -> Result<BlockingWifi<EspWifi<'static>>, sys::EspError> {
    let mut wifi = BlockingWifi::wrap(EspWifi::new(modem, sysloop.clone(), Some(nvs))?, sysloop)?;

    wifi.set_configuration(&Configuration::Client(ClientConfiguration {
        ssid: WIFI_SSID.try_into().expect("PROBE_WIFI_SSID too long"),
        password: WIFI_PASS.try_into().expect("PROBE_WIFI_PASS too long"),
        auth_method: AuthMethod::WPA2Personal,
        ..Default::default()
    }))?;

    wifi.start()?;
    wifi.connect()?;
    wifi.wait_netif_up()?;

    let ip = wifi.wifi().sta_netif().get_ip_info()?;
    // SSID deliberately not logged: the run transcript gets pasted into an issue.
    log::info!("Wi-Fi associated, got IP {:?}", ip.ip);

    Ok(wifi)
}

fn fail_setup(what: &str, e: sys::EspError) -> ! {
    log::error!("FAIL setup: {what}: {e:?}");
    park();
}

/// ESP-IDF `main` is not meant to return; park so the monitor keeps the transcript on screen.
fn park() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}
