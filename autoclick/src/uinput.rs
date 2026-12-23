//! A tiny virtual mouse on /dev/uinput. It only ever presses buttons; the
//! pointer stays wherever the user leaves it, so clicks land under the cursor.

use std::ffi::CString;
use std::io;
use std::mem::size_of;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::thread::sleep;
use std::time::Duration;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const SYN_REPORT: u16 = 0;
const REL_X: u16 = 0x00;
const REL_Y: u16 = 0x01;
const BUS_USB: u16 = 0x03;

// ioctl request numbers from <linux/uinput.h>.
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503; // _IOW('U', 3, struct uinput_setup)
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "left" | "l" | "1" => Some(Self::Left),
            "right" | "r" | "3" => Some(Self::Right),
            "middle" | "m" | "2" => Some(Self::Middle),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
        }
    }

    fn code(self) -> u16 {
        match self {
            Self::Left => 0x110,
            Self::Right => 0x111,
            Self::Middle => 0x112,
        }
    }
}

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputEvent {
    time: libc::timeval,
    kind: u16,
    code: u16,
    value: i32,
}

pub struct VirtualMouse {
    fd: OwnedFd,
}

fn check(ret: libc::c_int, what: &str) -> io::Result<()> {
    if ret < 0 {
        let err = io::Error::last_os_error();
        return Err(io::Error::new(err.kind(), format!("{what}: {err}")));
    }
    Ok(())
}

impl VirtualMouse {
    pub fn new() -> io::Result<Self> {
        let path = CString::new("/dev/uinput").unwrap();
        let raw = unsafe { libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if raw < 0 {
            let err = io::Error::last_os_error();
            return Err(io::Error::new(
                err.kind(),
                format!("cannot open /dev/uinput ({err}); your user needs write access to it"),
            ));
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let f = fd.as_raw_fd();

        unsafe {
            check(libc::ioctl(f, UI_SET_EVBIT, EV_KEY as libc::c_int), "UI_SET_EVBIT EV_KEY")?;
            for b in [Button::Left, Button::Right, Button::Middle] {
                check(libc::ioctl(f, UI_SET_KEYBIT, b.code() as libc::c_int), "UI_SET_KEYBIT")?;
            }
            // Relative axes make libinput classify the device as a pointer.
            check(libc::ioctl(f, UI_SET_EVBIT, EV_REL as libc::c_int), "UI_SET_EVBIT EV_REL")?;
            check(libc::ioctl(f, UI_SET_RELBIT, REL_X as libc::c_int), "UI_SET_RELBIT REL_X")?;
            check(libc::ioctl(f, UI_SET_RELBIT, REL_Y as libc::c_int), "UI_SET_RELBIT REL_Y")?;

            let mut setup = UinputSetup {
                id: InputId { bustype: BUS_USB, vendor: 0x1d6b, product: 0xac1c, version: 1 },
                name: [0; 80],
                ff_effects_max: 0,
            };
            let name = b"autoclick virtual mouse";
            setup.name[..name.len()].copy_from_slice(name);
            check(libc::ioctl(f, UI_DEV_SETUP, &setup as *const UinputSetup), "UI_DEV_SETUP")?;
            check(libc::ioctl(f, UI_DEV_CREATE), "UI_DEV_CREATE")?;
        }
        Ok(Self { fd })
    }

    fn emit(&self, kind: u16, code: u16, value: i32) -> io::Result<()> {
        let ev = InputEvent { time: libc::timeval { tv_sec: 0, tv_usec: 0 }, kind, code, value };
        let n = unsafe {
            libc::write(
                self.fd.as_raw_fd(),
                &ev as *const InputEvent as *const libc::c_void,
                size_of::<InputEvent>(),
            )
        };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn set(&self, button: Button, down: bool) -> io::Result<()> {
        self.emit(EV_KEY, button.code(), down as i32)?;
        self.emit(EV_SYN, SYN_REPORT, 0)
    }

    /// Press and release `button`, holding it down for `hold`.
    pub fn click(&self, button: Button, hold: Duration) -> io::Result<()> {
        self.set(button, true)?;
        if !hold.is_zero() {
            sleep(hold);
        }
        self.set(button, false)
    }

    /// Release every button, so a stop mid-press never leaves one stuck down.
    pub fn release_all(&self) {
        for b in [Button::Left, Button::Right, Button::Middle] {
            let _ = self.set(b, false);
        }
    }
}

impl Drop for VirtualMouse {
    fn drop(&mut self) {
        self.release_all();
        unsafe {
            libc::ioctl(self.fd.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}
