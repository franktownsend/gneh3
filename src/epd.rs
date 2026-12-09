// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! The wire between the Pi and the e-paper panel.
//!
//! The panel sits on the Pi's SPI bus (chip select CE0) plus four GPIO pins. Everything it
//! hears is a command byte, sent with the data/command pin low, then that command's
//! settings, sent with the pin high. A picture is one long run of data. While the panel
//! is working it holds its busy pin low, and nothing else should be sent until it lets go.

use crate::Error;
use crate::panels::Panel;

#[cfg(target_os = "linux")]
mod wire {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use rppal::gpio::{Gpio, InputPin, OutputPin};
    use rppal::spi::{Bus, Mode, SlaveSelect, Spi};

    use crate::Error;
    use crate::panels::Panel;

    // GPIO pins, by BCM number, where the e-Paper HAT puts them.
    const RESET_PIN: u8 = 17;
    const DATA_PIN: u8 = 25; // low: a command follows; high: settings or picture
    const BUSY_PIN: u8 = 24; // low while the panel works
    const POWER_PIN: u8 = 18;

    const SPI_HZ: u32 = 4_000_000;
    const SPI_BLOCK: usize = 4096; // the most Linux's SPI driver takes in one transfer
    const GIVE_UP: Duration = Duration::from_secs(120); // a refresh takes about 30 seconds

    // The commands every supported panel shares.
    const PICTURE: u8 = 0x10;
    const POWER_OFF: u8 = 0x02;
    const POWER_ON: u8 = 0x04;
    const DEEP_SLEEP: u8 = 0x07;
    const REFRESH: u8 = 0x12;
    const DEEP_SLEEP_CHECK: u8 = 0xA5; // deep sleep only happens with this byte after it

    static INTERRUPTED: AtomicBool = AtomicBool::new(false);

    extern "C" fn interrupted(_: libc::c_int) {
        INTERRUPTED.store(true, Ordering::SeqCst);
    }

    fn pause(ms: u64) {
        sleep(Duration::from_millis(ms));
    }

    fn trouble(e: impl std::fmt::Display) -> Error {
        Error::new("ScreenError", format!("{e} (is SPI on, and is this user in the gpio and spi groups?)"))
    }

    struct Wire {
        spi: Option<Spi>,
        reset: OutputPin,
        data: OutputPin,
        power: OutputPin,
        busy: InputPin,
    }

    impl Wire {
        fn connect() -> Result<Wire, Error> {
            let gpio = Gpio::new().map_err(trouble)?;
            let output = |pin| gpio.get(pin).map(|p| p.into_output()).map_err(trouble);
            Ok(Wire {
                spi: Some(Spi::new(Bus::Spi0, SlaveSelect::Ss0, SPI_HZ, Mode::Mode0).map_err(trouble)?),
                reset: output(RESET_PIN)?,
                data: output(DATA_PIN)?,
                power: output(POWER_PIN)?,
                busy: gpio.get(BUSY_PIN).map_err(trouble)?.into_input_pulldown(),
            })
        }

        /// Bytes onto the bus, in blocks the SPI driver accepts.
        fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), Error> {
            let spi = self.spi.as_mut().ok_or_else(|| Error::new("ScreenError", "SPI is closed"))?;
            for block in bytes.chunks(SPI_BLOCK) {
                spi.write(block).map_err(trouble)?;
            }
            Ok(())
        }

        /// A command, then its settings, each settings byte in a transfer of its own.
        fn tell(&mut self, command: u8, settings: &[u8]) -> Result<(), Error> {
            self.data.set_low();
            self.send_bytes(&[command])?;
            if !settings.is_empty() {
                self.data.set_high();
                for &byte in settings {
                    self.send_bytes(&[byte])?;
                }
            }
            Ok(())
        }

        fn wait_until_idle(&mut self) -> Result<(), Error> {
            let started = Instant::now();
            while self.busy.is_low() {
                if INTERRUPTED.load(Ordering::SeqCst) {
                    return Err(Error::new("ScreenError", "stopped while the screen was busy"));
                }
                if started.elapsed() > GIVE_UP {
                    return Err(Error::new("ScreenError", "the screen stayed busy for two minutes"));
                }
                pause(5);
            }
            Ok(())
        }

        /// Power, a reset pulse, then the panel's start-up settings.
        fn wake(&mut self, panel: &Panel) -> Result<(), Error> {
            self.power.set_high();
            for (level, ms) in [(true, 20), (false, 2), (true, 20)] {
                if level { self.reset.set_high() } else { self.reset.set_low() }
                pause(ms);
            }
            self.wait_until_idle()?;
            pause(30);
            for (command, settings) in panel.init {
                self.tell(*command, settings)?;
            }
            if panel.power_on_at_init {
                self.tell(POWER_ON, &[])?;
                self.wait_until_idle()?;
            }
            Ok(())
        }

        /// Send a picture (two pixels a byte) and have the panel show it.
        fn draw(&mut self, picture: &[u8]) -> Result<(), Error> {
            self.tell(PICTURE, &[])?;
            self.data.set_high();
            self.send_bytes(picture)?;
            self.tell(POWER_ON, &[])?;
            self.wait_until_idle()?;
            self.tell(REFRESH, &[0x00])?;
            self.wait_until_idle()?;
            self.tell(POWER_OFF, &[0x00])?;
            self.wait_until_idle()
        }

        /// Deep sleep, then let go of the bus and every pin.
        fn rest(&mut self) {
            let _ = self.tell(DEEP_SLEEP, &[DEEP_SLEEP_CHECK]);
            pause(2000);
            self.spi = None;
            self.reset.set_low();
            self.data.set_low();
            self.power.set_low();
        }
    }

    pub fn show(panel: &Panel, picture: &[u8]) -> Result<(), Error> {
        // If systemd stops a stuck refresh, still put the screen to sleep below.
        unsafe {
            libc::signal(libc::SIGTERM, interrupted as *const () as libc::sighandler_t);
            libc::signal(libc::SIGINT, interrupted as *const () as libc::sighandler_t);
        }
        let mut wire = Wire::connect()?;
        let result = wire.wake(panel).and_then(|_| wire.draw(picture));
        wire.rest(); // left powered, the panel can be damaged; it keeps the picture without power anyway
        if INTERRUPTED.load(Ordering::SeqCst) {
            return Err(Error::new("ScreenError", "stopped"));
        }
        result
    }
}

#[cfg(target_os = "linux")]
pub fn show(panel: &Panel, picture: &[u8]) -> Result<(), Error> {
    wire::show(panel, picture)
}

#[cfg(not(target_os = "linux"))]
pub fn show(_panel: &Panel, _picture: &[u8]) -> Result<(), Error> {
    Err(Error::new("ScreenError", "there is no e-paper screen on this computer; try `gneh3 preview`"))
}
