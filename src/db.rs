//! Index SQLite de la photothèque. Les fichiers de l'utilisateur ne sont jamais modifiés ici.
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Photo,
    Video,
}

#[derive(Clone, Debug)]
pub struct Media {
    pub id: i64,
    pub path: PathBuf,
    pub size: i64,
    pub mtime: i64,
    /// Secondes « heure locale » (sans fuseau) depuis 1970.
    pub taken: i64,
    pub kind: Kind,
    pub w: u32,
    pub h: u32,
    pub duration: f64,
    pub camera: String,
    pub exposure: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub place: String,
    pub fav: bool,
    pub archived: bool,
    pub trashed: Option<i64>,
    pub note: String,
}

impl Media {
    pub fn name(&self) -> String {
        self.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }
    pub fn aspect(&self) -> f32 {
        if self.w == 0 || self.h == 0 {
            if self.kind == Kind::Video { 16.0 / 9.0 } else { 4.0 / 3.0 }
        } else {
            (self.w as f32 / self.h as f32).clamp(0.4, 3.2)
        }
    }
    pub fn is_screenshot(&self) -> bool {
        let p = self.path.to_string_lossy().to_lowercase();
        self.kind == Kind::Photo
            && (p.contains("screenshot") || p.contains("capture d") || p.contains("captures d"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Sort {
    Newest,
    Oldest,
    Name,
    Size,
}

#[derive(Clone, Debug)]
pub struct Album {
    pub id: i64,
    pub name: String,
    pub items: Vec<i64>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub folders: Vec<PathBuf>,
    pub setup_done: bool,
    pub dark: bool,
    pub row_height: f32,
    pub square: bool,
    pub sort: Sort,
    pub filter: Option<bool>,
    pub ai_enabled: bool,
    pub ai_strength: f32,
    /// Modèle poussé (détail recréé) plutôt que le modèle rapide.
    pub ai_deep: bool,
    pub video_ai: bool,
    pub hq_video: bool,
    pub hwdec: bool,
    pub resume: bool,
    pub volume: f64,
    pub sub_size: f64,
    pub audio_lang: String,
    pub sub_lang: String,
    pub auto_update: bool,
    pub slideshow_secs: f32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            folders: vec![],
            setup_done: false,
            dark: true,
            row_height: 190.0,
            square: false,
            sort: Sort::Newest,
            filter: None,
            ai_enabled: false,
            ai_strength: 0.85,
            ai_deep: true,
            video_ai: false,
            hq_video: true,
            hwdec: true,
            resume: true,
            volume: 100.0,
            sub_size: 46.0,
            audio_lang: String::new(),
            sub_lang: "fr,fra,fre".into(),
            auto_update: true,
            slideshow_secs: 4.0,
        }
    }
}

pub fn data_dir() -> PathBuf {
    let d = std::env::var_os("RUSTALGIA_DATA").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into())).join("Rustalgia")
    });
    let _ = std::fs::create_dir_all(d.join("thumbs"));
    d
}

pub struct Db(pub Connection);

type R<T> = rusqlite::Result<T>;

impl Db {
    pub fn open() -> R<Self> {
        Self::init(Connection::open(data_dir().join("library.db"))?)
    }
    fn init(c: Connection) -> R<Self> {
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        c.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;
            CREATE TABLE IF NOT EXISTS media(
              id INTEGER PRIMARY KEY, path TEXT UNIQUE NOT NULL, size INTEGER, mtime INTEGER, taken INTEGER,
              kind INTEGER, w INTEGER, h INTEGER, duration REAL DEFAULT 0, camera TEXT DEFAULT '', exposure TEXT DEFAULT '',
              lat REAL, lon REAL, place TEXT DEFAULT '', fav INTEGER DEFAULT 0, archived INTEGER DEFAULT 0,
              trashed INTEGER, note TEXT DEFAULT '', missing INTEGER DEFAULT 0, position REAL DEFAULT 0);
            CREATE INDEX IF NOT EXISTS media_taken ON media(taken);
            CREATE TABLE IF NOT EXISTS albums(id INTEGER PRIMARY KEY, name TEXT NOT NULL, created INTEGER);
            CREATE TABLE IF NOT EXISTS album_items(
              album INTEGER REFERENCES albums(id) ON DELETE CASCADE,
              media INTEGER REFERENCES media(id) ON DELETE CASCADE, PRIMARY KEY(album, media));
            CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY, v TEXT);",
        )?;
        Ok(Self(c))
    }

    pub fn settings(&self) -> Settings {
        self.0
            .query_row("SELECT v FROM kv WHERE k='settings'", [], |r| r.get::<_, String>(0))
            .optional()
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save_settings(&self, s: &Settings) -> R<()> {
        let v = serde_json::to_string(s).unwrap_or_default();
        self.0.execute("INSERT OR REPLACE INTO kv VALUES('settings',?1)", [v]).map(|_| ())
    }

    fn row(r: &Row) -> R<Media> {
        Ok(Media {
            id: r.get(0)?,
            path: PathBuf::from(r.get::<_, String>(1)?),
            size: r.get(2)?,
            mtime: r.get(3)?,
            taken: r.get(4)?,
            kind: if r.get::<_, i64>(5)? == 1 { Kind::Video } else { Kind::Photo },
            w: r.get(6)?,
            h: r.get(7)?,
            duration: r.get(8)?,
            camera: r.get(9)?,
            exposure: r.get(10)?,
            lat: r.get(11)?,
            lon: r.get(12)?,
            place: r.get(13)?,
            fav: r.get(14)?,
            archived: r.get(15)?,
            trashed: r.get(16)?,
            note: r.get(17)?,
        })
    }

    pub fn all(&self) -> R<Vec<Media>> {
        self.0
            .prepare(
                "SELECT id,path,size,mtime,taken,kind,w,h,duration,camera,exposure,lat,lon,place,fav,archived,trashed,note
                 FROM media WHERE missing=0 ORDER BY taken DESC, id DESC",
            )?
            .query_map([], Self::row)?
            .collect()
    }

    /// (mtime, taille, manquant) d'un fichier déjà indexé.
    pub fn stamps(&self) -> R<std::collections::HashMap<PathBuf, (i64, i64, bool)>> {
        self.0
            .prepare("SELECT path,mtime,size,missing FROM media")?
            .query_map([], |r| Ok((PathBuf::from(r.get::<_, String>(0)?), (r.get(1)?, r.get(2)?, r.get(3)?))))?
            .collect()
    }

    /// Insère ou rafraîchit un média sans toucher à ses favoris, albums, archive ou corbeille.
    pub fn upsert(&self, m: &Media) -> R<i64> {
        self.0.query_row(
            "INSERT INTO media(path,size,mtime,taken,kind,w,h,duration,camera,exposure,lat,lon,place)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(path) DO UPDATE SET size=?2,mtime=?3,taken=?4,kind=?5,w=?6,h=?7,duration=?8,camera=?9,
               exposure=?10,lat=?11,lon=?12,place=?13,missing=0 RETURNING id",
            params![
                m.path.to_string_lossy(), m.size, m.mtime, m.taken, (m.kind == Kind::Video) as i64, m.w, m.h,
                m.duration, m.camera, m.exposure, m.lat, m.lon, m.place
            ],
            |r| r.get(0),
        )
    }

    pub fn set_missing(&self, p: &Path) -> R<()> {
        self.0.execute("UPDATE media SET missing=1 WHERE path=?1", [p.to_string_lossy()]).map(|_| ())
    }
    pub fn set_present(&self, p: &Path) -> R<()> {
        self.0.execute("UPDATE media SET missing=0 WHERE path=?1", [p.to_string_lossy()]).map(|_| ())
    }
    pub fn video_info(&self, p: &Path, w: u32, h: u32, dur: f64, taken: Option<i64>) -> R<()> {
        self.0
            .execute(
                "UPDATE media SET w=?2,h=?3,duration=?4,taken=coalesce(?5,taken) WHERE path=?1",
                params![p.to_string_lossy(), w, h, dur, taken],
            )
            .map(|_| ())
    }
    pub fn image_size(&self, p: &Path, w: u32, h: u32) -> R<()> {
        self.0
            .execute("UPDATE media SET w=?2,h=?3 WHERE path=?1", params![p.to_string_lossy(), w, h])
            .map(|_| ())
    }

    fn each(&mut self, sql: &str, ids: &[i64], v: Option<i64>) -> R<()> {
        let t = self.0.transaction()?;
        {
            let mut s = t.prepare(sql)?;
            for id in ids {
                s.execute(params![id, v])?;
            }
        }
        t.commit()
    }
    pub fn set_fav(&mut self, ids: &[i64], v: bool) -> R<()> {
        self.each("UPDATE media SET fav=?2 WHERE id=?1", ids, Some(v as i64))
    }
    pub fn set_archived(&mut self, ids: &[i64], v: bool) -> R<()> {
        self.each("UPDATE media SET archived=?2 WHERE id=?1", ids, Some(v as i64))
    }
    pub fn set_trashed(&mut self, ids: &[i64], v: Option<i64>) -> R<()> {
        self.each("UPDATE media SET trashed=?2 WHERE id=?1", ids, v)
    }
    pub fn set_note(&self, id: i64, note: &str) -> R<()> {
        self.0.execute("UPDATE media SET note=?2 WHERE id=?1", params![id, note]).map(|_| ())
    }
    pub fn forget(&self, id: i64) -> R<()> {
        self.0.execute("DELETE FROM media WHERE id=?1", [id]).map(|_| ())
    }

    pub fn position(&self, p: &Path) -> f64 {
        let k = format!("pos:{}", p.to_string_lossy());
        self.0
            .query_row("SELECT v FROM kv WHERE k=?1", [k], |r| r.get::<_, String>(0))
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.0)
    }
    pub fn set_position(&self, p: &Path, v: f64) -> R<()> {
        let k = format!("pos:{}", p.to_string_lossy());
        self.0.execute("INSERT OR REPLACE INTO kv VALUES(?1,?2)", params![k, v.to_string()]).map(|_| ())
    }

    pub fn albums(&self) -> R<Vec<Album>> {
        let mut v: Vec<Album> = self
            .0
            .prepare("SELECT id,name FROM albums ORDER BY created DESC, id DESC")?
            .query_map([], |r| Ok(Album { id: r.get(0)?, name: r.get(1)?, items: vec![] }))?
            .collect::<R<_>>()?;
        let mut s = self.0.prepare(
            "SELECT media FROM album_items JOIN media ON media.id=media WHERE album=?1 AND missing=0 ORDER BY taken DESC",
        )?;
        for a in &mut v {
            a.items = s.query_map([a.id], |r| r.get(0))?.collect::<R<_>>()?;
        }
        Ok(v)
    }
    pub fn new_album(&self, name: &str) -> R<i64> {
        self.0.execute("INSERT INTO albums(name,created) VALUES(?1,?2)", params![name, crate::media::now()])?;
        Ok(self.0.last_insert_rowid())
    }
    pub fn rename_album(&self, id: i64, name: &str) -> R<()> {
        self.0.execute("UPDATE albums SET name=?2 WHERE id=?1", params![id, name]).map(|_| ())
    }
    pub fn delete_album(&self, id: i64) -> R<()> {
        self.0.execute("DELETE FROM albums WHERE id=?1", [id]).map(|_| ())
    }
    pub fn add_to_album(&mut self, album: i64, ids: &[i64]) -> R<()> {
        self.each("INSERT OR IGNORE INTO album_items(media,album) VALUES(?1,?2)", ids, Some(album))
    }
    pub fn remove_from_album(&mut self, album: i64, ids: &[i64]) -> R<()> {
        self.each("DELETE FROM album_items WHERE media=?1 AND album=?2", ids, Some(album))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(p: &str) -> Media {
        Media {
            id: 0, path: p.into(), size: 1, mtime: 1, taken: 5, kind: Kind::Photo, w: 4, h: 3, duration: 0.0,
            camera: String::new(), exposure: String::new(), lat: None, lon: None, place: String::new(), fav: false,
            archived: false, trashed: None, note: String::new(),
        }
    }
    #[test]
    fn reindexing_keeps_user_data() {
        let mut d = Db::init(Connection::open_in_memory().unwrap()).unwrap();
        let id = d.upsert(&m("a.jpg")).unwrap();
        d.set_fav(&[id], true).unwrap();
        let al = d.new_album("Été").unwrap();
        d.add_to_album(al, &[id]).unwrap();
        d.set_missing(Path::new("a.jpg")).unwrap();
        assert!(d.all().unwrap().is_empty());
        assert_eq!(d.upsert(&m("a.jpg")).unwrap(), id);
        assert!(d.all().unwrap()[0].fav);
        assert_eq!(d.albums().unwrap()[0].items, vec![id]);
        d.forget(id).unwrap();
        assert!(d.albums().unwrap()[0].items.is_empty());
    }
}
