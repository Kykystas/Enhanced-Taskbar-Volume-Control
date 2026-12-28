use serde_json::{json, Value};
use std::{collections::BTreeSet, env, fs, io::{self, Write}, path::{Path, PathBuf}};
use windows::{core::PCWSTR, Win32::{Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS}, Security::Cryptography::{BCryptCloseAlgorithmProvider, BCryptHash, BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA256_ALGORITHM}, System::Registry::*}};

const HOST: &str = "com.kykystas.etvc.browser";
const ID: &str = "pfflpmicoblhempodcdkdbhankjgnddm";
const CHROME: &str = r"Software\Google\Chrome\NativeMessagingHosts";
const BROWSERS: [(&str, &[&str], &[&str]); 8] = [
 ("Google Chrome", &[CHROME], &[r"Google\Chrome\Application\chrome.exe"]),
 ("Chrome Beta", &[CHROME,r"Software\Google\Chrome Beta\NativeMessagingHosts"], &[r"Google\Chrome Beta\Application\chrome.exe"]),
 ("Microsoft Edge", &[r"Software\Microsoft\Edge\NativeMessagingHosts"], &[r"Microsoft\Edge\Application\msedge.exe"]),
 ("Brave", &[r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts",CHROME], &[r"BraveSoftware\Brave-Browser\Application\brave.exe"]),
 ("Vivaldi", &[r"Software\Vivaldi\NativeMessagingHosts",CHROME], &[r"Vivaldi\Application\vivaldi.exe"]),
 ("Opera", &[r"Software\Opera Software\NativeMessagingHosts",r"Software\Opera Software\Opera Stable\NativeMessagingHosts",CHROME], &[r"Opera\launcher.exe",r"Programs\Opera\launcher.exe",r"Opera\opera.exe",r"Programs\Opera\opera.exe"]),
 ("Opera GX", &[r"Software\Opera Software\NativeMessagingHosts",r"Software\Opera Software\Opera GX Stable\NativeMessagingHosts",CHROME], &[r"Opera GX\launcher.exe",r"Programs\Opera GX\launcher.exe",r"Opera GX\opera.exe",r"Programs\Opera GX\opera.exe"]),
 ("Yandex Browser / Яндекс Браузер", &[r"Software\Yandex\YandexBrowser\NativeMessagingHosts",CHROME], &[r"Yandex\YandexBrowser\Application\browser.exe"]),
];

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Key { view: u32, path: String }
fn roots(selected: &[usize]) -> Vec<Key> {
 let mut keys=BTreeSet::new();
 for i in selected { for root in BROWSERS[*i].1 {for view in [KEY_WOW64_32KEY.0,KEY_WOW64_64KEY.0] {keys.insert(Key {view,path:format!("{root}\\{HOST}")});}}}
 keys.into_iter().collect()
}
fn decode64(s: &str) -> Result<Vec<u8>, String> {
 let bytes=s.as_bytes();if bytes.is_empty() || bytes.len()%4!=0 {return Err("Invalid public key encoding".into())}
 let mut result=Vec::new();
 for (i,c) in bytes.chunks_exact(4).enumerate(){
  let digit=|b|match b{b'A'..=b'Z'=>Some(b-b'A'),b'a'..=b'z'=>Some(b-b'a'+26),b'0'..=b'9'=>Some(b-b'0'+52),b'+'=>Some(62),b'/'=>Some(63),_=>None};
  let a=digit(c[0]).ok_or("Invalid base64")?;let b=digit(c[1]).ok_or("Invalid base64")?;
  let pad2=c[2]==b'=';let pad3=c[3]==b'=';
  if (pad2||pad3)&&i+1!=bytes.len()/4 || (pad2&&!pad3) {return Err("Invalid base64 padding".into())}
  let cc=if pad2 {0}else{digit(c[2]).ok_or("Invalid base64")?};let d=if pad3{0}else{digit(c[3]).ok_or("Invalid base64")?};
  if (pad2&&b&15!=0)||(pad3&&!pad2&&cc&3!=0){return Err("Noncanonical base64".into())}
  result.push(a<<2|b>>4);if !pad2{result.push(b<<4|cc>>2)}if !pad3{result.push(cc<<6|d)}
 }
 Ok(result)
}
fn extension_id(public_key:&str)->Result<String,String>{
 let key=decode64(public_key)?;let mut hash=[0u8;32];let mut alg=BCRYPT_ALG_HANDLE::default();
 unsafe {BCryptOpenAlgorithmProvider(&mut alg,BCRYPT_SHA256_ALGORITHM,PCWSTR::null(),BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)).ok().map_err(|e|e.to_string())?;let res=BCryptHash(alg,None,&key,&mut hash);let _=BCryptCloseAlgorithmProvider(alg,0);res.ok().map_err(|e|e.to_string())?;}
 Ok(hash[..16].iter().flat_map(|b|[char::from(b'a'+(b>>4)),char::from(b'a'+(b&15))]).collect())
}
fn bundle(dir:&Path)->Result<(String,String,Value),String>{
 let host=dir.join("etvc-browser-host.exe");if !host.is_file(){return Err("Missing etvc-browser-host.exe / Не найден файл etvc-browser-host.exe".into())}
 let manifest:Value=serde_json::from_slice(&fs::read(dir.join("browser-extension/manifest.json")).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
 let key=manifest["key"].as_str().ok_or("Bundled extension public key missing")?;
 let id=extension_id(key)?;if id!=ID{return Err("Unexpected extension ID; download a clean release / Неизвестный ID расширения".into())}
 let declared=fs::read_to_string(dir.join("browser-extension/development-id.txt")).map_err(|e|e.to_string())?;if declared.trim()!=id{return Err("Bundled extension ID file does not match the key".into())}
 let path=dir.join(format!("{HOST}.json")).to_str().ok_or("Unsupported folder path")?.to_owned();
 let host=host.to_str().ok_or("Unsupported executable path")?;
 let payload=json!({"name":HOST,"description":"Enhanced Taskbar Volume Control Browser Edition","path":host,"type":"stdio","allowed_origins":[format!("chrome-extension://{id}/")]});
 Ok((id,path,payload))
}
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
struct Handle(HKEY); impl Drop for Handle {fn drop(&mut self){unsafe{let _=RegCloseKey(self.0);}}}
trait Registry {fn read(&self,k:&Key)->Result<Option<String>,String>;fn set(&mut self,k:&Key,v:&str)->Result<(),String>;fn remove(&mut self,k:&Key)->Result<(),String>;}
struct WindowsRegistry;
fn open(k:&Key,access:REG_SAM_FLAGS)->Result<Option<Handle>,String>{
 let p=wide(&k.path);let mut key=HKEY::default();let code=unsafe{RegOpenKeyExW(HKEY_CURRENT_USER,PCWSTR(p.as_ptr()),0,access|REG_SAM_FLAGS(k.view),&mut key)};
 if code==ERROR_FILE_NOT_FOUND{return Ok(None)} if code!=ERROR_SUCCESS{return Err(format!("Registry open failed: {}",code.0))} Ok(Some(Handle(key)))
}
impl Registry for WindowsRegistry {
 fn read(&self,k:&Key)->Result<Option<String>,String>{
  let Some(key)=open(k,KEY_QUERY_VALUE)? else{return Ok(None)};let mut len=0u32;let mut ty=REG_VALUE_TYPE::default();
  let code=unsafe{RegQueryValueExW(key.0,PCWSTR::null(),None,Some(&mut ty),None,Some(&mut len))};if code==ERROR_FILE_NOT_FOUND{return Ok(None)} if code!=ERROR_SUCCESS||ty!=REG_SZ||len>65536||len%2!=0{return Err("Unexpected registry value type or size".into())}
  let mut data=vec![0u16;(len/2) as usize];let code=unsafe{RegQueryValueExW(key.0,PCWSTR::null(),None,Some(&mut ty),Some(data.as_mut_ptr().cast()),Some(&mut len))};if code!=ERROR_SUCCESS||ty!=REG_SZ{return Err("Registry value changed during read".into())}
  data.truncate((len/2) as usize);while data.last()==Some(&0){data.pop();}String::from_utf16(&data).map(Some).map_err(|_|"Invalid registry path".into())
 }
 fn set(&mut self,k:&Key,v:&str)->Result<(),String>{
  let p=wide(&k.path);let mut key=HKEY::default();let code=unsafe{RegCreateKeyExW(HKEY_CURRENT_USER,PCWSTR(p.as_ptr()),0,PCWSTR::null(),REG_OPTION_NON_VOLATILE,KEY_SET_VALUE|REG_SAM_FLAGS(k.view),None,&mut key,None)};
  if code!=ERROR_SUCCESS{return Err(format!("Registry create failed: {}",code.0))}let key=Handle(key);let v=wide(v);let bytes=unsafe{std::slice::from_raw_parts(v.as_ptr().cast(),v.len()*2)};let code=unsafe{RegSetValueExW(key.0,PCWSTR::null(),0,REG_SZ,Some(bytes))};if code!=ERROR_SUCCESS{return Err(format!("Registry write failed: {}",code.0))}Ok(())
 }
 fn remove(&mut self,k:&Key)->Result<(),String>{
  let Some(key)=open(k,KEY_SET_VALUE)? else{return Ok(())};let code=unsafe{RegDeleteValueW(key.0,PCWSTR::null())};if code!=ERROR_SUCCESS&&code!=ERROR_FILE_NOT_FOUND{return Err(format!("Registry remove failed: {}",code.0))}Ok(())
 }
}
fn preflight(reg:&impl Registry,keys:&[Key],path:&str)->Result<(),String>{
 for k in keys {if reg.read(k)?.is_some_and(|v|!v.eq_ignore_ascii_case(path)){return Err(format!("Another installation is registered at {}. Unregister it from its own folder first. / Другая установка уже зарегистрирована. Сначала отключите прежнюю версию.",k.path))}}
 Ok(())
}
fn register(reg:&mut impl Registry,keys:&[Key],path:&str)->Result<usize,String>{
 preflight(reg,keys,path)?;let mut done=Vec::new();let result=(||{for k in keys {match reg.read(k)?{Some(v) if v.eq_ignore_ascii_case(path)=>continue,Some(_)=>return Err("Registry changed; registration cancelled".into()),None=>{reg.set(k,path)?;done.push(k.clone());if reg.read(k)?.as_deref()!=Some(path){return Err("Registration readback mismatch".into())}}}}Ok::<_,String>(done.len())})();
 if let Err(error)=result {let mut rollback_failed=false;for k in done.iter().rev(){match reg.read(k){Ok(Some(v)) if v.eq_ignore_ascii_case(path)=>{if reg.remove(k).is_err(){rollback_failed=true}},Err(_)=>rollback_failed=true,_=>{}}}return Err(if rollback_failed{format!("{error}; rollback incomplete, use Unregister-Browser.bat") }else{error})} result
}
fn unregister(reg:&mut impl Registry,keys:&[Key],path:&str)->Result<usize,String>{let mut n=0;for k in keys{if reg.read(k)?.is_some_and(|v|v.eq_ignore_ascii_case(path)){reg.remove(k)?;n+=1}}Ok(n)}
fn manifest_file(path:&Path,payload:&Value)->Result<bool,String>{
 if path.exists(){let old:Value=serde_json::from_slice(&fs::read(path).map_err(|e|e.to_string())?).map_err(|_|"Existing host manifest is not valid JSON; no changes made")?;if old!=*payload{return Err("Existing host manifest differs. Unregister the old installation first.".into())}return Ok(false)}
 let bytes=serde_json::to_vec_pretty(payload).map_err(|e|e.to_string())?;let mut file=fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e|e.to_string())?;if let Err(e)=file.write_all(&bytes).and_then(|_|file.sync_all()){drop(file);let _=fs::remove_file(path);return Err(e.to_string())}Ok(true)
}
fn detected()->Vec<usize>{
 let bases=["ProgramFiles","ProgramFiles(x86)","LOCALAPPDATA"].iter().filter_map(|k|env::var_os(k)).map(PathBuf::from).collect::<Vec<_>>();
 BROWSERS.iter().enumerate().filter(|(_,b)|bases.iter().any(|base|b.2.iter().any(|rel|base.join(rel).is_file()))).map(|(i,_)|i).collect()
}
fn selection(s:&str,installed:&[usize])->Result<Vec<usize>,String>{
 if s.trim().eq_ignore_ascii_case("a"){if installed.is_empty(){return Err("No known install paths detected; choose numbers / Выберите номера браузеров".into())}return Ok(installed.to_vec())}
 let values=s.split(|c:char|c==','||c.is_whitespace()).filter(|v|!v.is_empty()).map(|v|v.parse::<usize>().ok().filter(|n|(1..=BROWSERS.len()).contains(n)).map(|n|n-1).ok_or("Choose 1–8 separated by commas or spaces".into())).collect::<Result<BTreeSet<_>,String>>()?;
 if values.is_empty(){return Err("Select at least one browser".into())}Ok(values.into_iter().collect())
}
fn input(prompt:&str)->Result<String,String>{print!("{prompt}");io::stdout().flush().map_err(|e|e.to_string())?;let mut s=String::new();io::stdin().read_line(&mut s).map_err(|e|e.to_string())?;Ok(s.trim().to_owned())}
fn run()->Result<(),String>{
 let dir=env::current_exe().map_err(|e|e.to_string())?.parent().ok_or("Missing executable folder")?.to_owned();let (id,path,payload)=bundle(&dir)?;
 let args=env::args().skip(1).collect::<Vec<_>>();let remove=args.iter().any(|a|a=="--unregister");let dry=args.iter().any(|a|a=="--dry-run");let mut chosen=None;let mut i=0;
 while i<args.len(){match args[i].as_str(){"--unregister"|"--dry-run"=>{},"--browsers"=>{i+=1;chosen=Some(args.get(i).ok_or("Missing browser selection")?.as_str());},_=>return Err("Unknown option".into())}i+=1;}
 let installed=detected();println!("\nETVC Browser Edition — {} / {}\nExtension ID: {id}\n",if remove{"Unregister"}else{"Register"},if remove{"Отключение"}else{"Подключение"});
 let selected=if remove{(0..BROWSERS.len()).collect::<Vec<_>>()}else if let Some(s)=chosen{selection(s,&installed)?}else{
  for (i,b) in BROWSERS.iter().enumerate(){println!("  {}. {}{}",i+1,b.0,if installed.contains(&i){" [installed / найден]"}else{""});}
  println!("  A. All detected / Все найденные\n  Q. Cancel / Отмена\n");let s=input("Select browser numbers (e.g. 1,8) / Номера браузеров (например, 1,8): ")?;if s.eq_ignore_ascii_case("q"){println!("Cancelled / Отменено");return Ok(())} selection(&s,&installed)?
 };
 let keys=roots(&selected);println!("Browsers / Браузеры: {}",selected.iter().map(|i|BROWSERS[*i].0).collect::<Vec<_>>().join(", "));
 println!("Only this extension's Native Messaging host in your Windows account. Some browsers also use Chrome's shared host registry location.\nТолько локальная связь этого расширения. Некоторые браузеры используют общий раздел Chrome.\nNo extensions installed, no browser settings changed. / Расширения не устанавливаются, настройки браузеров не меняются.");
 if dry {for k in &keys{println!("DRY RUN HKCU\\{} ({})",k.path,if k.view==KEY_WOW64_32KEY.0{"32-bit"}else{"64-bit"});}println!("Manifest / Файл: {path}\nOK: no changes / Без изменений");return Ok(())}
 let confirm=input("Continue? [Y/N] / Продолжить? [Y/N]: ")?;if !confirm.eq_ignore_ascii_case("y"){println!("Cancelled / Отменено");return Ok(())}
 let mut reg=WindowsRegistry;
 if remove{let n=unregister(&mut reg,&keys,&path)?;println!("Unregistered {n} matching entries. / Удалено {n} подходящих записей.");}
 else{preflight(&reg,&keys,&path)?;let p=Path::new(&path);let created=manifest_file(p,&payload)?;match register(&mut reg,&keys,&path){Ok(n)=>println!("Connected: {n} new entries. Start the Browser Edition app; load the bundled unpacked extension if not installed.\nГотово: {n} новых записей. Запустите Browser Edition; загрузите распакованное расширение, если ещё не установлено."),Err(e)=>{if created && keys.iter().all(|k|matches!(reg.read(k),Ok(None))){let _=fs::remove_file(p);}return Err(e)}}}
 Ok(())
}
fn main(){if let Err(e)=run(){eprintln!("ERROR / ОШИБКА: {e}\nNo administrator rights are needed. Check the extracted folder and existing installation.\nПрава администратора не нужны. Проверьте папку распаковки и прежнюю установку.");std::process::exit(1)}}

#[cfg(test)] mod tests {
 use super::*; use std::collections::BTreeMap;
 #[derive(Default)] struct Mock{values:BTreeMap<Key,String>,fail:Option<Key>}
 impl Registry for Mock{fn read(&self,k:&Key)->Result<Option<String>,String>{Ok(self.values.get(k).cloned())}fn set(&mut self,k:&Key,v:&str)->Result<(),String>{if self.fail.as_ref()==Some(k){return Err("simulated".into())}self.values.insert(k.clone(),v.into());Ok(())}fn remove(&mut self,k:&Key)->Result<(),String>{self.values.remove(k);Ok(())}}
 #[test]fn stable_id(){let manifest:Value=serde_json::from_str(include_str!("../../browser-extension/manifest.json")).unwrap();assert_eq!(extension_id(manifest["key"].as_str().unwrap()).unwrap(),ID);assert!(extension_id("broken===").is_err());}
 #[test]fn exact_origins_and_views(){let keys=roots(&[0,7]);assert_eq!(keys.len(),4);assert!(keys.iter().all(|k|k.path.ends_with(HOST)));assert!(keys.iter().any(|k|k.path.contains("YandexBrowser")));assert!(!keys.iter().any(|k|k.path.contains("Edge")));}
 #[test]fn menu_selection(){assert_eq!(selection("8, 1 1",&[]).unwrap(),vec![0,7]);assert_eq!(selection("A",&[0,7]).unwrap(),vec![0,7]);assert!(selection("9",&[]).is_err());assert!(selection("A",&[]).is_err());}
 #[test]fn full_preflight_and_rollback(){let keys=roots(&[0,7]);let mut m=Mock::default();m.values.insert(keys[2].clone(),"other".into());assert!(register(&mut m,&keys,"test").is_err());assert_eq!(m.values.len(),1);m.values.clear();m.fail=Some(keys[2].clone());assert!(register(&mut m,&keys,"test").is_err());assert!(m.values.is_empty());}
 #[test]fn real_registry_scratch_only(){
  let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
  let path=format!("Software\\ETVC-Registrar-QA-{}-{stamp}",std::process::id());
  let mut reg=WindowsRegistry;let key=Key{view:KEY_WOW64_64KEY.0,path:path.clone()};
  struct Cleanup(Key);impl Drop for Cleanup{fn drop(&mut self){let p=wide(&self.0.path);unsafe{let _=RegDeleteKeyExW(HKEY_CURRENT_USER,PCWSTR(p.as_ptr()),self.0.view,0);}}}
  let _cleanup=Cleanup(key.clone());assert_eq!(reg.read(&key).unwrap(),None);
  let value="C:\\Folder With Spaces\\Проверка\\host.json";reg.set(&key,value).unwrap();assert_eq!(reg.read(&key).unwrap().as_deref(),Some(value));reg.remove(&key).unwrap();assert_eq!(reg.read(&key).unwrap(),None);
 }
 #[test]fn matching_unregister_only(){let keys=roots(&[0,7]);let mut m=Mock::default();assert_eq!(register(&mut m,&keys,"C:\\Folder With Spaces\\host.json").unwrap(),4);assert_eq!(register(&mut m,&keys,"C:\\Folder With Spaces\\host.json").unwrap(),0);m.values.insert(keys[0].clone(),"other".into());assert_eq!(unregister(&mut m,&keys,"C:\\Folder With Spaces\\host.json").unwrap(),3);assert_eq!(m.values[&keys[0]],"other");}
}