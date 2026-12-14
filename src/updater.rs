use crate::backend;
use serde::Deserialize;
use sha2::{Digest,Sha256};
use std::{fs,io::{Read,Write},path::{Path,PathBuf},time::Duration};

const API:&str="https://api.github.com/repos/Jfdedit3/Lll/releases?per_page=30";
const NAME:&str="OpenChatStudio-Setup-x64.exe";
const LIMIT:u64=512*1024*1024;

#[derive(Clone)]
pub struct Update{pub tag:String,pub url:String,pub hash:String,pub size:u64}
#[derive(Deserialize)]
struct Release{tag_name:String,draft:bool,assets:Vec<Asset>}
#[derive(Deserialize)]
struct Asset{name:String,browser_download_url:String,size:u64,digest:Option<String>}
fn version(s:&str)->Option<[u64;3]>{
    let s=s.strip_prefix('v').unwrap_or(s);
    let mut p=s.split('.');
    let v=[p.next()?.parse().ok()?,p.next()?.parse().ok()?,p.next()?.parse().ok()?];
    if p.next().is_some(){None}else{Some(v)}
}
fn trusted_asset(url:&str,tag:&str,name:&str)->bool{
    url==format!("https://github.com/Jfdedit3/Lll/releases/download/{tag}/{name}")
}
fn hash_valid(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit())}
fn http()->backend::Result<reqwest::Client>{
    reqwest::Client::builder().user_agent("OpenChatStudio-Windows-Updater")
        .connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::custom(|attempt|{
            let u=attempt.url();
            let allowed=matches!(u.host_str(),Some("github.com"|"release-assets.githubusercontent.com"|"objects.githubusercontent.com"|"github-releases.githubusercontent.com"));
            if attempt.previous().len()<5&&u.scheme()=="https"&&allowed{attempt.follow()}else{attempt.error("Redirection non autorisée")}
        })).build().map_err(|_|"Impossible d'initialiser le service de mise à jour.".into())
}
fn runtime()->backend::Result<tokio::runtime::Runtime>{
    tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e|e.to_string())
}
pub fn check()->backend::Result<Option<Update>>{
    runtime()?.block_on(async{
        let http=http()?;
        let releases:Vec<Release>=http.get(API).timeout(Duration::from_secs(25)).send().await.map_err(|_|"GitHub inaccessible.")?
            .error_for_status().map_err(|e|format!("GitHub : {}",e.status().map(|s|s.to_string()).unwrap_or_default()))?
            .json().await.map_err(|_|"Catalogue des versions invalide.")?;
        let current=version(env!("CARGO_PKG_VERSION")).ok_or("Version locale invalide.")?;
        let mut candidates:Vec<_>=releases.into_iter().filter(|r|!r.draft&&version(&r.tag_name).is_some_and(|v|v>current)).collect();
        candidates.sort_by_key(|r|std::cmp::Reverse(version(&r.tag_name)));
        for r in candidates{
            let Some(asset)=r.assets.iter().find(|a|a.name==NAME&&a.size>0&&a.size<=LIMIT&&trusted_asset(&a.browser_download_url,&r.tag_name,NAME))else{continue;};
            let mut hash=asset.digest.as_deref().and_then(|d|d.strip_prefix("sha256:")).filter(|h|hash_valid(h)).map(str::to_owned);
            if hash.is_none(){
                if let Some(sum)=r.assets.iter().find(|a|a.name=="SHA256.txt"&&a.size<4096&&trusted_asset(&a.browser_download_url,&r.tag_name,"SHA256.txt")){
                    let response=http.get(&sum.browser_download_url).timeout(Duration::from_secs(25)).send().await.map_err(|_|"Somme SHA256 inaccessible.")?.error_for_status().map_err(|_|"Somme SHA256 indisponible.")?;
                    let bytes=response.bytes().await.map_err(|_|"Somme SHA256 illisible.")?;
                    if bytes.len()<=4096{hash=String::from_utf8_lossy(&bytes).split_whitespace().find(|s|hash_valid(s)).map(str::to_owned);}
                }
            }
            if let Some(hash)=hash{return Ok(Some(Update{tag:r.tag_name,url:asset.browser_download_url.clone(),hash:hash.to_lowercase(),size:asset.size}));}
        }
        Ok(None)
    })
}
pub fn download(update:&Update)->backend::Result<PathBuf>{
    if !trusted_asset(&update.url,&update.tag,NAME)||!hash_valid(&update.hash)||update.size==0||update.size>LIMIT{return Err("Métadonnées de mise à jour non valides.".into());}
    let base=backend::data_dir().join("updates");
    fs::create_dir_all(&base).map_err(|e|e.to_string())?;
    let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?.as_nanos();
    let dir=base.join(format!("{}-{stamp}",update.tag));
    fs::create_dir(&dir).map_err(|e|e.to_string())?;
    let path=dir.join(NAME);
    let result=runtime()?.block_on(async{
        let mut response=http()?.get(&update.url).send().await.map_err(|_|"Téléchargement impossible.")?.error_for_status().map_err(|_|"Installateur indisponible.")?;
        let mut file=fs::OpenOptions::new().create_new(true).write(true).open(&path).map_err(|e|e.to_string())?;
        let mut hasher=Sha256::new();let mut size=0u64;
        while let Some(chunk)=response.chunk().await.map_err(|_|"Téléchargement interrompu.")?{
            size+=chunk.len() as u64;
            if size>update.size||size>LIMIT{return Err("Taille de téléchargement incorrecte.".into());}
            hasher.update(&chunk);file.write_all(&chunk).map_err(|e|e.to_string())?;
        }
        file.sync_all().map_err(|e|e.to_string())?;
        if size!=update.size||format!("{:x}",hasher.finalize())!=update.hash{return Err("Vérification SHA-256 échouée. Installation bloquée.".into());}
        Ok(path.clone())
    });
    if result.is_err(){let _=fs::remove_dir_all(&dir);}
    result
}
pub fn launch(path:&Path,update:&Update)->backend::Result<()>{
    let base=backend::data_dir().join("updates").canonicalize().map_err(|e|e.to_string())?;
    let actual=path.canonicalize().map_err(|e|e.to_string())?;
    if !actual.starts_with(base)||actual.file_name().and_then(|s|s.to_str())!=Some(NAME){return Err("Chemin de mise à jour invalide.".into());}
    let mut file=fs::File::open(&actual).map_err(|e|e.to_string())?;
    if file.metadata().map_err(|e|e.to_string())?.len()!=update.size{return Err("Taille de l'installateur modifiée.".into());}
    let mut hasher=Sha256::new();let mut buf=[0u8;65536];let mut total=0u64;
    loop{let n=file.read(&mut buf).map_err(|e|e.to_string())?;if n==0{break;}total+=n as u64;if total>update.size{return Err("Installateur modifié.".into());}hasher.update(&buf[..n]);}
    if total!=update.size||format!("{:x}",hasher.finalize())!=update.hash{return Err("SHA-256 incorrect avant installation.".into());}
    drop(file);
    std::process::Command::new(actual).args(["/SILENT","/NORESTART","/CLOSEAPPLICATIONS"]).spawn().map(|_|()).map_err(|e|format!("Installateur : {e}"))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn versions(){assert!(version("v0.10.0")>version("0.9.9"));assert!(version("v0.4.2-beta").is_none());}
    #[test]fn asset_validation(){assert!(trusted_asset("https://github.com/Jfdedit3/Lll/releases/download/v0.4.2/OpenChatStudio-Setup-x64.exe","v0.4.2",NAME));assert!(!trusted_asset("https://evil.example/Setup.exe","v0.4.2",NAME));assert!(!hash_valid("bad"));}
}
