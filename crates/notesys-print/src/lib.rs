//! Safe Win32 printer enumeration using an 8-byte-aligned `Vec<u64>` backing buffer
//! so casting to `*const PRINTER_INFO_4W` never violates alignment requirements.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrinterEntry {
    pub name: String,
    pub is_local: bool,
}

/// Convert a raw byte count into the minimum number of `u64` words required to hold it.
pub const fn aligned_u64_words(bytes_needed: usize) -> usize {
    bytes_needed.div_ceil(std::mem::size_of::<u64>())
}

#[cfg(windows)]
pub fn enumerate_printers() -> Result<Vec<PrinterEntry>, String> {
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError};
    use windows_sys::Win32::Graphics::Printing::{
        EnumPrintersW, PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_INFO_4W,
    };

    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let mut bytes_needed: u32 = 0;
    let mut returned: u32 = 0;

    // A successful zero-length query means there are no printers.
    // SAFETY: Win32 EnumPrintersW/GetLastError/ShellExecuteW/COM calls pass valid aligned buffers and check return codes.
    let probe = unsafe {
        EnumPrintersW(flags, std::ptr::null(), 4, std::ptr::null_mut(), 0, &mut bytes_needed, &mut returned)
    };
    if probe != 0 && bytes_needed == 0 {
        return Ok(Vec::new());
    }
    // SAFETY: Win32 EnumPrintersW/GetLastError/ShellExecuteW/COM calls pass valid aligned buffers and check return codes.
    if probe == 0 && (unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER || bytes_needed == 0) {
        return Err("EnumPrintersW could not determine the buffer size".into());
    }

    let mut buffer = vec![0_u64; aligned_u64_words(bytes_needed as usize)];
    // Use the requested capacity, which already fits the API's u32 parameter.
    // SAFETY: Win32 EnumPrintersW/GetLastError/ShellExecuteW/COM calls pass valid aligned buffers and check return codes.
    let ok = unsafe {
        EnumPrintersW(flags, std::ptr::null(), 4, buffer.as_mut_ptr().cast(), bytes_needed, &mut bytes_needed, &mut returned)
    };
    if ok == 0 {
        return Err("EnumPrintersW failed to enumerate system printers".into());
    }

    let len = buffer.len() * std::mem::size_of::<u64>();
    let count = returned as usize;
    if count > len / std::mem::size_of::<PRINTER_INFO_4W>() {
        return Err("EnumPrintersW returned an invalid entry count".into());
    }
    // The buffer is u64-aligned and we checked the count against its byte capacity.
    // SAFETY: Win32 EnumPrintersW/GetLastError/ShellExecuteW/COM calls pass valid aligned buffers and check return codes.
    let infos = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<PRINTER_INFO_4W>(), count) };
    let base = buffer.as_ptr() as usize;
    let mut out = Vec::with_capacity(count);
    for info in infos {
        let address = info.pPrinterName as usize;
        let Some(offset) = address.checked_sub(base).filter(|&n| n < len && n % 2 == 0) else {
            continue;
        };
        // SAFETY: Win32 EnumPrintersW/GetLastError/ShellExecuteW/COM calls pass valid aligned buffers and check return codes.
        let words = unsafe {
            std::slice::from_raw_parts(buffer.as_ptr().cast::<u16>().add(offset / 2), (len - offset) / 2)
        };
        let Some(end) = words.iter().position(|&word| word == 0) else {
            continue;
        };
        out.push(PrinterEntry {
            name: String::from_utf16_lossy(&words[..end]),
            is_local: (info.Attributes & 0x0000_0040) != 0,
        });
    }
    Ok(out)
}

#[cfg(not(windows))]
pub fn enumerate_printers() -> Result<Vec<PrinterEntry>, String> {
    Ok(Vec::new())
}

/// Submit a PDF to the platform's current print handler.
pub fn print_pdf(path: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
        use windows_sys::Win32::UI::Shell::ShellExecuteW;

        let path: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let verb: Vec<_> = "print".encode_utf16().chain(Some(0)).collect();
        // ShellExecute may delegate to COM-based handlers, so the calling thread (a worker since
        // printing moved off the UI thread) must have COM initialised, as Microsoft documents.
        // SAFETY: plain Win32 calls with valid, NUL-terminated wide strings; the COM init is
        // balanced below only when it succeeded on this thread.
        // SAFETY: Win32 EnumPrintersW/GetLastError/ShellExecuteW/COM calls pass valid aligned buffers and check return codes.
        let com = unsafe { CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) };
        // SAFETY: Win32 EnumPrintersW/GetLastError/ShellExecuteW/COM calls pass valid aligned buffers and check return codes.
        let code = unsafe {
            ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), path.as_ptr(), std::ptr::null(), std::ptr::null(), 1)
        } as isize;
        if com >= 0 {
            // SAFETY: Win32 EnumPrintersW/GetLastError/ShellExecuteW/COM calls pass valid aligned buffers and check return codes.
            unsafe { CoUninitialize() };
        }
        if code <= 32 {
            return Err("Windows could not find a PDF application supporting Print".into());
        }
    }
    #[cfg(not(windows))]
    {
        let output = std::process::Command::new("lp").arg(path).output().map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u64_backing_buffer_satisfies_pointer_alignment() {
        let words = aligned_u64_words(137);
        let buf = vec![0u64; words];
        let ptr = buf.as_ptr() as usize;
        assert_eq!(ptr % std::mem::align_of::<u64>(), 0);
        assert!(words * 8 >= 137);
    }
}
