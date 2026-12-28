#[path="../browser_bridge.rs"] mod bridge;
use std::io::{BufReader,Write};
use std::net::{TcpStream,Ipv4Addr,Shutdown};
use std::sync::OnceLock;
static DIAGNOSTICS:OnceLock<bool>=OnceLock::new();
fn trace(line:&str){
 if DIAGNOSTICS.get()!=Some(&true){return}
 if let Ok(mut f)=std::fs::OpenOptions::new().append(true).create(true).open(bridge::folder().join("host-diagnostics.log")){
   let millis=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
   let _=writeln!(f,"{millis} pid={} {line}",std::process::id());
 }
}
fn host()->Result<(),Box<dyn std::error::Error>>{
 let origin=std::env::args().nth(1).ok_or("Missing extension origin")?;
 let path=std::env::current_exe()?.with_file_name("com.kykystas.etvc.browser.json");
 let manifest:serde_json::Value=serde_json::from_slice(&std::fs::read(path)?)?;
 if !origin.starts_with("chrome-extension://")||!manifest["allowed_origins"].as_array().is_some_and(|list|list.iter().any(|v|v.as_str()==Some(origin.as_str()))){return Err("Extension origin not permitted".into())}
 let config:serde_json::Value=serde_json::from_slice(&std::fs::read(bridge::endpoint())?)?;
 let _=DIAGNOSTICS.set(config["diagnostics"].as_bool().unwrap_or(false));
 let token=config["token"].as_str().ok_or("Missing token")?;
 let port=u16::try_from(config["port"].as_u64().ok_or("Missing port")?)?;
 let pid=bridge::browser_process().ok_or("Not launched by a supported browser")?;
 let mut socket=TcpStream::connect((Ipv4Addr::LOCALHOST,port))?;socket.set_nodelay(true)?;
 bridge::write_line(&mut socket,&bridge::hello(token,pid))?;
 trace("connected to companion");
 let mut outgoing=socket.try_clone()?;
 let output=std::thread::spawn(move||{
   let mut reader=BufReader::new(&mut outgoing);
   let mut stdout=std::io::stdout().lock();
   loop{
    match bridge::read_line(&mut reader){
      Ok(Some(message))=>{if let Err(e)=bridge::write_native(&mut stdout,&message){trace(&format!("stdout write failed: {:?} / {:?}",e.kind(),e.raw_os_error()));break}},
      Ok(None)=>{trace("companion socket EOF");break},
      Err(e)=>{trace(&format!("companion socket read failed: {:?} / {:?}",e.kind(),e.raw_os_error()));break},
    }
   }
   std::process::exit(0);
 });
 let mut stdin=std::io::stdin().lock();
 loop{
  match bridge::read_native(&mut stdin){
   Ok(Some(message))=>if let Err(e)=bridge::write_line(&mut socket,&message){trace(&format!("companion write failed: {:?} / {:?}",e.kind(),e.raw_os_error()));break},
   Ok(None)=>{trace("browser stdin EOF");break},
   Err(e)=>{trace(&format!("browser frame read failed: {:?} / {:?}",e.kind(),e.raw_os_error()));break},
  }
 }
 let _=socket.shutdown(Shutdown::Both);let _=output.join();
 Ok(())
}
fn main(){if let Err(e)=host(){trace("host startup failed");eprintln!("{e}");std::process::exit(1)}}
