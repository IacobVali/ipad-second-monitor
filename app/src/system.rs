//! Small Windows helpers: saved settings, hidden commands and running as administrator.
use crate::words::t;
use std::{os::windows::process::CommandExt, process::Command};
use windows::{
    Win32::{
        Foundation::CloseHandle,
        NetworkManagement::IpHelper::{GAA_FLAG_SKIP_DNS_SERVER, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH},
        Networking::WinSock::{AF_INET, SOCKADDR_IN},
        System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        UI::{
            Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::{HSTRING, PCWSTR, w},
};
use windows_registry::CURRENT_USER;

const SETTINGS: &str = r"Software\Second Screen";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn setting(name: &str) -> String {
    CURRENT_USER.open(SETTINGS).and_then(|k| k.get_string(name)).unwrap_or_default()
}

pub fn set_setting(name: &str, value: &str) {
    let _ = CURRENT_USER.create(SETTINGS).and_then(|k| k.set_string(name, value));
}

pub fn starts_with_windows() -> bool {
    CURRENT_USER.open(RUN).and_then(|k| k.get_string("Second Screen")).is_ok()
}

/// Also called at each start while on, so the entry survives moving the program.
pub fn start_with_windows(on: bool) -> Result<(), String> {
    let key = CURRENT_USER.create(RUN).map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_string("Second Screen", format!("\"{}\" --tray", exe.display()))
    } else {
        key.remove_value("Second Screen")
    }
    .map_err(|e| e.to_string())
}

/// Runs a console program without a window; gives its exit code.
pub fn hidden(program: &str, args: &[&str]) -> Option<i32> {
    Command::new(program).args(args).creation_flags(CREATE_NO_WINDOW).output().ok()?.status.code()
}

/// Runs this program again as administrator and waits; gives its exit code.
pub fn elevated(args: &str) -> Result<u32, String> {
    let exe = HSTRING::from(std::env::current_exe().map_err(|e| e.to_string())?.as_os_str());
    let args = HSTRING::from(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let mut code = 1;
    unsafe {
        ShellExecuteExW(&mut info).map_err(|_| t("Windows permission was not given"))?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
    }
    Ok(code)
}

/// This PC's addresses on networks that exist only inside it, for Linux and virtual machines.
pub fn inside_addresses() -> Vec<String> {
    let mut size = 64 * 1024;
    let mut list = vec![0u64; size as usize / 8];
    let first: *mut IP_ADAPTER_ADDRESSES_LH = list.as_mut_ptr().cast();
    let mut found = vec![];
    unsafe {
        if GetAdaptersAddresses(AF_INET.0 as u32, GAA_FLAG_SKIP_DNS_SERVER, None, Some(first), &mut size) != 0 {
            return found;
        }
        let mut adapter = first;
        while let Some(a) = adapter.as_ref() {
            let name = a.FriendlyName.to_string().unwrap_or_default();
            // Other "vEthernet" networks can be the real one, shared with a virtual machine.
            if name.starts_with("vEthernet (WSL") || name.starts_with("vEthernet (Default Switch") {
                let mut at = a.FirstUnicastAddress;
                while let Some(address) = at.as_ref() {
                    let ip = (*address.Address.lpSockaddr.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr;
                    found.push(std::net::Ipv4Addr::from(ip.to_ne_bytes()).to_string());
                    at = address.Next;
                }
            }
            adapter = a.Next;
        }
    }
    found
}

pub fn basic_auth(user: &str, password: &str) -> String {
    format!("Basic {}", base64(format!("{user}:{password}").as_bytes()))
}

const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = vec![];
    for chunk in text.trim_end_matches('=').as_bytes().chunks(4) {
        let mut n = 0u32;
        for c in chunk {
            n = n << 6 | ABC.iter().position(|a| a == c)? as u32;
        }
        let bytes = (n << (6 * (4 - chunk.len()))).to_be_bytes();
        out.extend(&bytes[1..chunk.len()]);
    }
    Some(out)
}

pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn basic_auth_matches_the_standard_example() {
        assert_eq!(super::basic_auth("Aladdin", "open sesame"), "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==");
        assert_eq!(super::basic_auth("a", "bc"), "Basic YTpiYw==");
    }

    #[test]
    fn base64_comes_back() {
        for bytes in [&b""[..], b"a", b"ab", b"abc", &[0, 255, 128, 7]] {
            assert_eq!(super::from_base64(&super::base64(bytes)).unwrap(), bytes);
        }
        assert!(super::from_base64("a!b=").is_none());
    }
}
