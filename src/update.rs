//! Mise à jour via les versions publiées sur GitHub. L'installateur n'est lancé que si son SHA-256 correspond.
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const API: &str = "https://api.github.com/repos/mathisadv-cpu/rustalgia/releases/latest";
const DOWNLOADS: &str = "https://github.com/mathisadv-cpu/rustalgia/releases/download/";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Downloading(String, f32),
    Ready(String, PathBuf),
    Failed(String),
}
pub type Shared = Arc<Mutex<State>>;

fn parse(v: &str) -> Option<[u64; 3]> {
    let mut i = v.trim_start_matches('v').split('.').map(|p| p.parse::<u64>().ok());
    let r = [i.next()??, i.next()??, i.next()??];
    i.next().is_none().then_some(r)
}
pub fn newer(remote: &str, local: &str) -> bool {
    matches!((parse(remote), parse(local)), (Some(a), Some(b)) if a > b)
}

pub fn check(st: Shared, ctx: egui::Context) {
    {
        let mut s = st.lock().unwrap();
        if matches!(*s, State::Checking | State::Downloading(..) | State::Ready(..)) {
            return;
        }
        *s = State::Checking;
    }
    std::thread::spawn(move || {
        let r = run(&st, &ctx).unwrap_or_else(State::Failed);
        *st.lock().unwrap() = r;
        ctx.request_repaint();
    });
}

fn run(st: &Shared, ctx: &egui::Context) -> Result<State, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(15)))
        .user_agent("rustalgia-updater")
        .build()
        .into();
    let j: serde_json::Value = match agent.get(API).call() {
        Ok(mut r) => r.body_mut().read_json().map_err(|e| e.to_string())?,
        Err(ureq::Error::StatusCode(404)) => return Ok(State::UpToDate),
        Err(e) => return Err(e.to_string()),
    };
    let tag = j["tag_name"].as_str().unwrap_or_default();
    if !newer(tag, VERSION) {
        return Ok(State::UpToDate);
    }
    let v = tag.trim_start_matches('v').to_string();
    let a = j["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with("-setup.exe"))))
        .ok_or("installateur absent de la version publiée")?;
    let sum = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).ok_or("empreinte de l'installateur absente")?;
    let url = a["browser_download_url"].as_str().filter(|u| u.starts_with(DOWNLOADS)).ok_or("adresse inattendue")?;
    let dir = crate::db::data_dir().join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = dir.join(format!("rustalgia-{v}-setup.exe"));
    let mut r = agent.get(url).call().map_err(|e| e.to_string())?;
    let total = a["size"].as_u64().unwrap_or(0).max(1);
    let mut rd = r.body_mut().with_config().limit(1 << 30).reader();
    let mut f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
    let (mut h, mut n, mut buf) = (Sha256::new(), 0u64, vec![0u8; 1 << 17]);
    loop {
        let k = rd.read(&mut buf).map_err(|e| e.to_string())?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        f.write_all(&buf[..k]).map_err(|e| e.to_string())?;
        n += k as u64;
        *st.lock().unwrap() = State::Downloading(v.clone(), n as f32 / total as f32);
        ctx.request_repaint();
    }
    drop(f);
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if !got.eq_ignore_ascii_case(sum) {
        let _ = std::fs::remove_file(&out);
        return Err("empreinte de l'installateur incorrecte, fichier supprimé".into());
    }
    Ok(State::Ready(v, out))
}

pub fn install(p: &std::path::Path, relaunch: bool) -> std::io::Result<()> {
    let mut c = std::process::Command::new(p);
    c.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]);
    if relaunch {
        c.arg("/RELAUNCH=1");
    }
    c.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions() {
        use super::newer;
        assert!(newer("v0.10.0", "0.9.9"));
        assert!(!newer("v1.0.0", "1.0.0"));
        assert!(!newer("v0.9.0", "1.0.0"));
        assert!(!newer("latest", "1.0.0"));
        assert!(!newer("v2.0.0-beta", "1.0.0"));
    }
}
