// Run from a temporary directory, with this executable named chrome.exe.
// This mocks Chrome's stdin/stdout protocol without launching a real browser or touching its profile/registry.
use std::{io::{Read,Write,BufRead,BufReader},fs,net::{TcpListener,Ipv4Addr},path::PathBuf,process::{Command,Stdio},thread,time::Duration};
use std::os::windows::process::CommandExt;
fn write_native(w:&mut impl Write,s:&str){w.write_all(&(s.len() as u32).to_le_bytes()).unwrap();w.write_all(s.as_bytes()).unwrap();w.flush().unwrap();}
fn read_native(r:&mut impl Read)->String{let mut n=[0;4];r.read_exact(&mut n).unwrap();let len=u32::from_le_bytes(n) as usize;assert!(len<1024);let mut b=vec![0;len];r.read_exact(&mut b).unwrap();String::from_utf8(b).unwrap()}
fn main(){
 let args=std::env::args().skip(1).collect::<Vec<_>>();
 let tmp=PathBuf::from(&args[0]);let host=PathBuf::from(&args[1]);
 let log=tmp.join("harness.log");
 let listener=TcpListener::bind((Ipv4Addr::LOCALHOST,0)).unwrap();
 let dir=tmp.join("local").join("EnhancedTaskbarVolumeControlBrowser");fs::create_dir_all(&dir).unwrap();
 fs::write(dir.join("bridge.json"),format!(r#"{{"token":"qa-token","port":{},"diagnostics":true}}"#,listener.local_addr().unwrap().port())).unwrap();
 fs::write(host.with_file_name("com.kykystas.etvc.browser.json"),r#"{"allowed_origins":["chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"]}"#).unwrap();
 let server=thread::spawn(move||{
  let (mut socket,_)=listener.accept().unwrap();
  socket.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
  let mut reader=BufReader::new(socket.try_clone().unwrap());
  let mut line=String::new();reader.read_line(&mut line).unwrap();
  assert!(line.contains("\"kind\":\"hello\"")&&line.contains("\"protocol\":1")&&line.contains("\"token\":\"qa-token\""));
  socket.write_all(b"{\"kind\":\"ready\"}\n").unwrap();
  for seq in 1..=3{
   line.clear();reader.read_line(&mut line).unwrap();
   assert!(line.contains(&format!("\"seq\":{seq}")));
   socket.write_all(format!("{{\"kind\":\"ack\",\"seq\":{seq}}}\n").as_bytes()).unwrap();
  }
 });
 let mut p=Command::new(host).arg("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/").arg("--parent-window=0")
  .env("LOCALAPPDATA",tmp.join("local")).creation_flags(0x08000000)
  .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
 let mut input=p.stdin.take().unwrap();let mut output=p.stdout.take().unwrap();
 assert_eq!(read_native(&mut output),"{\"kind\":\"ready\"}");
 for seq in 1..=3{
   write_native(&mut input,&format!("{{\"kind\":\"snapshot\",\"seq\":{seq}}}"));
   assert_eq!(read_native(&mut output),format!("{{\"kind\":\"ack\",\"seq\":{seq}}}"));
   thread::sleep(Duration::from_millis(650));
 }
 drop(input);
 server.join().unwrap();
 let status=p.wait().unwrap();
 assert!(status.success());
 fs::write(log,"PASS actual host process stdin/stdout framing, parent executable identity and authenticated local TCP relay; 3 snapshots/acks without reconnect. Mock browser, not a real Chrome test.").unwrap();
}
