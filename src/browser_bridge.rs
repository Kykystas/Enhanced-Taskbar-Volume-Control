use serde_json::{json,Value};
use std::io::{self,BufRead,Read,Write};
use std::path::PathBuf;
use windows::Win32::{
    Foundation::CloseHandle,
    System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot,Process32FirstW,Process32NextW,PROCESSENTRY32W,TH32CS_SNAPPROCESS},
};
pub const MAX_FRAME:usize=512*1024;
pub fn folder()->PathBuf {std::env::var_os("LOCALAPPDATA").map(PathBuf::from).expect("LOCALAPPDATA is required").join("EnhancedTaskbarVolumeControlBrowser")}
pub fn endpoint()->PathBuf {folder().join("bridge.json")}
pub fn read_line(reader:&mut impl BufRead)->io::Result<Option<Value>> {
    let mut line=Vec::new();
    let n=reader.take((MAX_FRAME+1) as u64).read_until(b'\n',&mut line)?;
    if n==0{return Ok(None)}
    if n>MAX_FRAME||!line.ends_with(b"\n"){return Err(io::Error::new(io::ErrorKind::InvalidData,"Invalid IPC line"))}
    serde_json::from_slice(&line).map(Some).map_err(io::Error::other)
}
pub fn write_line(writer:&mut impl Write,v:&Value)->io::Result<()>{
    let b=serde_json::to_vec(v)?;
    if b.len()>=MAX_FRAME{return Err(io::Error::new(io::ErrorKind::InvalidData,"IPC message too long"))}
    writer.write_all(&b)?;writer.write_all(b"\n")?;writer.flush()
}
pub fn read_native(reader:&mut impl Read)->io::Result<Option<Value>>{
    let mut len=[0u8;4];
    if reader.read(&mut len[..1])?==0{return Ok(None)}
    reader.read_exact(&mut len[1..])?;
    let n=u32::from_le_bytes(len) as usize;
    if n==0||n>MAX_FRAME{return Err(io::Error::new(io::ErrorKind::InvalidData,"Invalid native frame"))}
    let mut b=vec![0u8;n];reader.read_exact(&mut b)?;
    serde_json::from_slice(&b).map(Some).map_err(io::Error::other)
}
pub fn write_native(writer:&mut impl Write,v:&Value)->io::Result<()>{
    let b=serde_json::to_vec(v)?;
    if b.len()>MAX_FRAME{return Err(io::Error::new(io::ErrorKind::InvalidData,"Native frame too long"))}
    writer.write_all(&(b.len() as u32).to_le_bytes())?;writer.write_all(&b)?;writer.flush()
}
pub fn browser_process()->Option<u32>{
    let snapshot=unsafe{CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0).ok()?};
    let mut records=std::collections::HashMap::new();
    let mut entry=PROCESSENTRY32W{dwSize:std::mem::size_of::<PROCESSENTRY32W>() as u32,..Default::default()};
    unsafe{
      let mut has=Process32FirstW(snapshot,&mut entry).is_ok();
      while has{
        let name=String::from_utf16_lossy(&entry.szExeFile[..entry.szExeFile.iter().position(|v|*v==0).unwrap_or(entry.szExeFile.len())]).to_ascii_lowercase();
        records.insert(entry.th32ProcessID,(entry.th32ParentProcessID,name));
        has=Process32NextW(snapshot,&mut entry).is_ok();
      }
      let _=CloseHandle(snapshot);
    }
    let mut current=std::process::id();
    for _ in 0..12{
      let (parent,name)=records.get(&current)?;
      if ["chrome.exe","msedge.exe","brave.exe","vivaldi.exe","opera.exe","browser.exe","chromium.exe","opera_gx.exe","yandex.exe"].contains(&name.as_str()){return Some(current)}
      if *parent==0||*parent==current{return None}
      current=*parent;
    }
    None
}
pub fn hello(token:&str,pid:u32)->Value{json!({"kind":"hello","protocol":1,"token":token,"pid":pid})}

#[cfg(test)]
mod tests{
 use super::*;
 use std::io::Cursor;
 #[test]fn native_framing_roundtrip(){let mut b=Vec::new();let v=json!({"kind":"reply","ok":true,"gain":75});write_native(&mut b,&v).unwrap();assert_eq!(read_native(&mut Cursor::new(b)).unwrap(),Some(v));}
 #[test]fn native_rejects_oversize(){let b=((MAX_FRAME+1) as u32).to_le_bytes();assert!(read_native(&mut Cursor::new(b)).is_err())}
 #[test]fn native_rejects_partial_header(){assert!(read_native(&mut Cursor::new(vec![2,0])).is_err())}
 #[test]fn native_rejects_invalid_json(){let mut b=vec![2,0,0,0];b.extend_from_slice(b"xx");assert!(read_native(&mut Cursor::new(b)).is_err())}
 #[test]fn native_eof_clean(){assert_eq!(read_native(&mut Cursor::new(Vec::<u8>::new())).unwrap(),None)}
 #[test]fn line_framing_roundtrip(){let mut b=Vec::new();let v=json!({"kind":"hello","protocol":1});write_line(&mut b,&v).unwrap();assert_eq!(read_line(&mut Cursor::new(b)).unwrap(),Some(v));}
 #[test]fn line_requires_terminator(){assert!(read_line(&mut Cursor::new(b"{}")).is_err())}
 #[test]fn line_rejects_oversize(){assert!(read_line(&mut Cursor::new(vec![b'x';MAX_FRAME+1])).is_err())}
}
