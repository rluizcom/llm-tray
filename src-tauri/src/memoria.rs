//! Leitura de memória do Windows: RAM disponível, VRAM pelo nvidia-smi e os processos que mais ocupam.

use serde::Serialize;
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::process::Command;

pub const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
pub const SEM_JANELA: u32 = 0x0800_0000; // CREATE_NO_WINDOW

/// Número com uma casa e vírgula decimal, para as mensagens ("8,7").
pub fn num(v: f64) -> String {
    format!("{v:.1}").replace('.', ",")
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Ram {
    pub disponivel: u64,
    pub total: u64,
}

/// RAM disponível e total, em bytes. "Disponível" é o mesmo número do AvailableMBytes que os scripts usavam.
pub fn ram() -> Ram {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return Ram::default();
    }
    Ram { disponivel: m.ullAvailPhys, total: m.ullTotalPhys }
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Vram {
    pub total_mib: u64,
    pub usada_mib: u64,
}

/// VRAM da primeira placa NVIDIA. Sem nvidia-smi (outra placa ou sem driver), None.
pub fn vram() -> Option<Vram> {
    let saida = Command::new("nvidia-smi")
        .args(["--query-gpu=memory.total,memory.used", "--format=csv,noheader,nounits"])
        .creation_flags(SEM_JANELA)
        .output()
        .ok()?;
    if !saida.status.success() {
        return None;
    }
    let texto = String::from_utf8_lossy(&saida.stdout);
    let mut partes = texto.lines().next()?.split(',').map(|p| p.trim().parse::<u64>());
    Some(Vram { total_mib: partes.next()?.ok()?, usada_mib: partes.next()?.ok()? })
}

#[derive(Clone, Debug, Serialize)]
pub struct Processo {
    pub nome: String,
    pub bytes: u64,
    pub quantos: u32,
}

/// Os `n` programas que mais ocupam RAM (working set), somando os processos de mesmo nome:
/// o Chrome aparece como um item só, e não como vinte.
pub fn maiores_processos(n: usize) -> Vec<Processo> {
    let mut por_nome: HashMap<String, (u64, u32)> = HashMap::new();
    for (pid, nome) in processos() {
        if let Some(ws) = working_set(pid) {
            let e = por_nome.entry(nome).or_default();
            e.0 += ws;
            e.1 += 1;
        }
    }
    let mut lista: Vec<Processo> = por_nome
        .into_iter()
        .map(|(nome, (bytes, quantos))| Processo { nome, bytes, quantos })
        .collect();
    lista.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    lista.truncate(n);
    lista
}

/// (pid, nome sem ".exe") de todos os processos.
pub fn processos() -> Vec<(u32, String)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let mut lista = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return lista;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let fim = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let nome = String::from_utf16_lossy(&e.szExeFile[..fim]);
            let nome = nome.strip_suffix(".exe").or_else(|| nome.strip_suffix(".EXE")).unwrap_or(&nome).to_string();
            lista.push((e.th32ProcessID, nome));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    lista
}

/// Working set de um processo, em bytes.
pub fn working_set(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = K32GetProcessMemoryInfo(h, &mut c, c.cb);
        CloseHandle(h);
        (ok != 0).then_some(c.WorkingSetSize as u64)
    }
}

/// Caminho completo do executável de um processo.
pub fn caminho(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut tam = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut tam);
        CloseHandle(h);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..tam as usize]))
    }
}

/// Se o processo ainda existe.
pub fn vivo(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut codigo = 0u32;
        let ok = GetExitCodeProcess(h, &mut codigo);
        CloseHandle(h);
        ok != 0 && codigo == STILL_ACTIVE as u32
    }
}

/// Encerra um processo pelo pid.
pub fn encerrar(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = TerminateProcess(h, 1);
        CloseHandle(h);
        ok != 0
    }
}
