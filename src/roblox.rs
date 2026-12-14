//! Roblox asset tools: download assets (audio, meshes, images, models, places, versions),
//! export meshes to OBJ, and save avatar pictures. Written for rokit against Roblox's
//! public web APIs; no code is taken from other projects.
//!
//! Since 2025 Roblox's asset delivery needs authentication. Two ways are supported:
//! an Open Cloud API key (recommended; any user's key can fetch public assets) or the
//! account's session cookie. Either secret is kept in the operating system's credential
//! store and is only ever sent to *.roblox.com.

use serde_json::Value;
use std::io::Read;
use std::time::Duration;

const KEYRING_SERVICE: &str = "rokit-roblox";
const UA: &str = "rokit/0.2 (desktop asset tool)";

#[derive(Clone, Debug, PartialEq)]
pub enum Auth {
    ApiKey(String),
    Cookie(String),
}

impl Auth {
    fn kind(&self) -> &'static str {
        match self {
            Auth::ApiKey(_) => "api_key",
            Auth::Cookie(_) => "cookie",
        }
    }
}

// ---------- credential storage ----------

pub fn load_auth() -> Option<Auth> {
    for (kind, make) in [("api_key", Auth::ApiKey as fn(String) -> Auth), ("cookie", Auth::Cookie as fn(String) -> Auth)] {
        if let Ok(e) = keyring::Entry::new(KEYRING_SERVICE, kind) {
            if let Ok(s) = e.get_password() {
                if !s.is_empty() {
                    return Some(make(s));
                }
            }
        }
    }
    None
}

pub fn save_auth(a: &Auth) -> Result<(), String> {
    sign_out();
    let secret = match a {
        Auth::ApiKey(s) | Auth::Cookie(s) => s,
    };
    keyring::Entry::new(KEYRING_SERVICE, a.kind())
        .and_then(|e| e.set_password(secret))
        .map_err(|e| format!("Could not save to the system credential store: {e}"))
}

pub fn sign_out() {
    for kind in ["api_key", "cookie"] {
        if let Ok(e) = keyring::Entry::new(KEYRING_SERVICE, kind) {
            let _ = e.delete_credential();
        }
    }
}

/// Pure: accepts either the bare cookie value or "name=value" and returns the value.
pub fn clean_cookie(s: &str) -> String {
    let s = s.trim().trim_matches('"');
    let s = s.strip_prefix(".ROBLOSECURITY=").unwrap_or(s);
    s.split(';').next().unwrap_or("").trim().to_string()
}

// ---------- pure helpers ----------

/// Pure: finds asset ids in pasted text: bare numbers or Roblox links
/// (catalog, library, store/asset, games, bundles, ...). Deduplicated, in order.
pub fn parse_asset_ids(text: &str) -> Vec<u64> {
    let mut out = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || c == ',') {
        let w = word.trim();
        if w.is_empty() {
            continue;
        }
        let id = if w.chars().all(|c| c.is_ascii_digit()) {
            w.parse().ok()
        } else if w.contains("roblox.com") || w.starts_with("rbxassetid://") {
            id_from_link(w)
        } else {
            None
        };
        if let Some(id) = id {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

fn id_from_link(w: &str) -> Option<u64> {
    if let Some(rest) = w.strip_prefix("rbxassetid://") {
        return rest.trim_end_matches('/').parse().ok();
    }
    // ?id=123 style
    for key in ["?id=", "&id=", "?assetId=", "&assetId="] {
        if let Some(i) = w.find(key) {
            let digits: String = w[i + key.len()..].chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(v) = digits.parse() {
                return Some(v);
            }
        }
    }
    let segs: Vec<&str> = w.split('/').collect();
    for (i, s) in segs.iter().enumerate() {
        if matches!(*s, "catalog" | "library" | "asset" | "games" | "bundles" | "hidden-catalog" | "marketplace" | "item") {
            if let Some(n) = segs.get(i + 1).and_then(|n| n.split(['?', '#']).next()).and_then(|n| n.parse().ok()) {
                return Some(n);
            }
        }
    }
    None
}

/// Pure: user ids or usernames from pasted text.
pub fn parse_users(text: &str) -> (Vec<u64>, Vec<String>) {
    let (mut ids, mut names) = (Vec::new(), Vec::new());
    for w in text.split(|c: char| c.is_whitespace() || c == ',') {
        let w = w.trim().trim_start_matches('@');
        if w.is_empty() {
            continue;
        }
        if w.contains("roblox.com/users/") {
            if let Some(n) = w.split("/users/").nth(1).and_then(|r| r.split('/').next()).and_then(|n| n.parse().ok()) {
                ids.push(n);
            }
        } else if w.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = w.parse() {
                ids.push(n);
            }
        } else if w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && (3..=20).contains(&w.len()) {
            names.push(w.to_string());
        }
    }
    (ids, names)
}

/// Pure: file extension for downloaded bytes, by content first and asset type second.
pub fn sniff_ext(bytes: &[u8], asset_type: Option<u32>) -> &'static str {
    let starts = |p: &[u8]| bytes.starts_with(p);
    if starts(b"OggS") {
        return "ogg";
    }
    if starts(b"ID3") || (bytes.len() > 1 && bytes[0] == 0xFF && bytes[1] & 0xE0 == 0xE0) {
        return "mp3";
    }
    if starts(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
        return "wav";
    }
    if starts(b"fLaC") {
        return "flac";
    }
    if starts(b"\x89PNG") {
        return "png";
    }
    if starts(b"\xFF\xD8\xFF") {
        return "jpg";
    }
    if starts(b"GIF8") {
        return "gif";
    }
    if starts(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return "webp";
    }
    if starts(b"version ") {
        return "mesh";
    }
    if starts(b"<roblox!") {
        return if asset_type == Some(9) { "rbxl" } else { "rbxm" };
    }
    if starts(b"<roblox") {
        return if asset_type == Some(9) { "rbxlx" } else { "rbxmx" };
    }
    if bytes.len() > 8 && &bytes[4..8] == b"ftyp" {
        return "mp4";
    }
    match asset_type {
        Some(1 | 11 | 12 | 13) => "png",
        Some(3) => "ogg",
        Some(4 | 40) => "mesh",
        Some(9) => "rbxl",
        Some(10 | 24 | 38) => "rbxm",
        Some(5) => "lua",
        _ => "bin",
    }
}

/// Pure: a readable Roblox asset type name.
pub fn asset_type_name(id: u32) -> &'static str {
    match id {
        1 => "Image",
        2 => "T-Shirt",
        3 => "Audio",
        4 => "Mesh",
        5 => "Lua",
        8 => "Hat",
        9 => "Place",
        10 => "Model",
        11 => "Shirt",
        12 => "Pants",
        13 => "Decal",
        17 => "Head",
        18 => "Face",
        19 => "Gear",
        24 => "Animation",
        38 => "Plugin",
        40 => "MeshPart",
        41..=47 => "Accessory",
        62 => "Video",
        _ => "Asset",
    }
}

/// Pure: safe file name from an asset name.
pub fn safe_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let s = s.trim().trim_matches('.').to_string();
    let s: String = s.chars().take(80).collect();
    if s.is_empty() {
        "asset".into()
    } else {
        s
    }
}

/// Pure: the CDN location and asset type from an asset delivery JSON reply (v1 Open Cloud or v2 shapes).
pub fn parse_delivery(v: &Value) -> Result<(String, Option<u32>), String> {
    let type_id = v.get("assetTypeId").and_then(|t| t.as_u64()).map(|t| t as u32);
    if let Some(l) = v.get("location").and_then(|l| l.as_str()) {
        return Ok((l.to_string(), type_id));
    }
    if let Some(l) = v.get("locations").and_then(|l| l.as_array()).and_then(|a| a.first()).and_then(|o| o.get("location")).and_then(|l| l.as_str()) {
        return Ok((l.to_string(), type_id));
    }
    let msg = v
        .get("errors")
        .and_then(|e| e.as_array())
        .and_then(|a| a.first())
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
        .unwrap_or("Roblox did not return a download location for this asset.");
    Err(msg.to_string())
}

// ---------- HTTP ----------

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout(Duration::from_secs(180)).user_agent(UA).build()
}

/// Secrets only ever go to Roblox's own servers.
fn is_roblox_host(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host == "roblox.com" || host.ends_with(".roblox.com")
}

fn get_json(url: &str, auth: Option<&Auth>) -> Result<Value, String> {
    let mut req = agent().get(url);
    if let Some(a) = auth {
        if !is_roblox_host(url) {
            return Err("Refusing to send credentials outside roblox.com.".into());
        }
        req = match a {
            Auth::ApiKey(k) => req.set("x-api-key", k),
            Auth::Cookie(c) => req.set("Cookie", &format!(".ROBLOSECURITY={c}")),
        };
    }
    match req.call() {
        Ok(r) => r.into_json::<Value>().map_err(|e| format!("Bad reply from Roblox: {e}")),
        Err(ureq::Error::Status(401, _)) => Err("Roblox says this needs signing in (401). Add an API key or sign in in the Account card.".into()),
        Err(ureq::Error::Status(403, _)) => Err("Roblox refused access (403). The asset may be private, or the key lacks permission.".into()),
        Err(ureq::Error::Status(404, _)) => Err("Asset not found (404).".into()),
        Err(ureq::Error::Status(429, _)) => Err("Roblox is rate limiting requests (429). Wait a minute and try again.".into()),
        Err(ureq::Error::Status(code, r)) => {
            let body = r.into_string().unwrap_or_default();
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            match parse_delivery(&v) {
                Err(m) if !body.is_empty() => Err(format!("HTTP {code}: {m}")),
                _ => Err(format!("HTTP {code} from Roblox.")),
            }
        }
        Err(e) => Err(format!("Network error: {e}")),
    }
}

fn post_json(url: &str, body: Value) -> Result<Value, String> {
    agent().post(url).send_json(body).map_err(|e| format!("Network error: {e}"))?.into_json::<Value>().map_err(|e| format!("Bad reply from Roblox: {e}"))
}

/// Downloads bytes from a CDN location; never sends credentials.
fn get_bytes(url: &str, mut on_progress: impl FnMut(f32)) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err("Unexpected download location.".into());
    }
    let r = agent().get(url).call().map_err(|e| format!("Download failed: {e}"))?;
    let total: Option<usize> = r.header("Content-Length").and_then(|v| v.parse().ok());
    let mut reader = r.into_reader().take(1 << 30);
    let mut buf = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut chunk).map_err(|e| format!("Download failed: {e}"))?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(t) = total.filter(|t| *t > 0) {
            on_progress((buf.len() as f32 / t as f32).min(1.0));
        }
    }
    Ok(buf)
}

pub struct AssetMeta {
    pub name: Option<String>,
    pub type_id: Option<u32>,
    pub creator: Option<String>,
}

/// Public catalog details (name, type, creator). Works without signing in for most assets.
pub fn asset_meta(id: u64) -> AssetMeta {
    match get_json(&format!("https://economy.roblox.com/v2/assets/{id}/details"), None) {
        Ok(v) => AssetMeta {
            name: v.get("Name").and_then(|n| n.as_str()).map(String::from),
            type_id: v.get("AssetTypeId").and_then(|n| n.as_u64()).map(|n| n as u32),
            creator: v.get("Creator").and_then(|c| c.get("Name")).and_then(|n| n.as_str()).map(String::from),
        },
        Err(_) => AssetMeta { name: None, type_id: None, creator: None },
    }
}

/// Raw asset bytes (optionally a specific version) and its type id.
pub fn fetch_asset(id: u64, version: Option<u32>, auth: &Auth, on_progress: impl FnMut(f32)) -> Result<(Vec<u8>, Option<u32>), String> {
    let ver = version.map(|v| format!("/version/{v}")).unwrap_or_default();
    let url = match auth {
        Auth::ApiKey(_) => format!("https://apis.roblox.com/asset-delivery-api/v1/assetId/{id}{ver}"),
        Auth::Cookie(_) => format!("https://assetdelivery.roblox.com/v2/assetId/{id}{ver}"),
    };
    let v = get_json(&url, Some(auth))?;
    let (location, type_id) = parse_delivery(&v)?;
    let bytes = get_bytes(&location, on_progress)?;
    Ok((bytes, type_id))
}

/// The signed-in user's name, to confirm a cookie works.
pub fn whoami(auth: &Auth) -> Result<String, String> {
    match auth {
        Auth::Cookie(_) => {
            let v = get_json("https://users.roblox.com/v1/users/authenticated", Some(auth))?;
            let name = v.get("name").and_then(|n| n.as_str()).unwrap_or("?");
            let display = v.get("displayName").and_then(|n| n.as_str()).unwrap_or(name);
            Ok(format!("{display} (@{name})"))
        }
        Auth::ApiKey(_) => Ok("Open Cloud API key".into()),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AvatarKind {
    Full,
    Bust,
    Headshot,
}

impl AvatarKind {
    pub fn endpoint(self) -> &'static str {
        match self {
            AvatarKind::Full => "avatar",
            AvatarKind::Bust => "avatar-bust",
            AvatarKind::Headshot => "avatar-headshot",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            AvatarKind::Full => "full",
            AvatarKind::Bust => "bust",
            AvatarKind::Headshot => "headshot",
        }
    }
    /// Largest size Roblox renders for this kind.
    pub fn max_size(self) -> u32 {
        match self {
            AvatarKind::Full => 720,
            _ => 420,
        }
    }
}

/// Resolves usernames to (id, name).
pub fn lookup_usernames(names: &[String]) -> Result<Vec<(u64, String)>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let v = post_json("https://users.roblox.com/v1/usernames/users", serde_json::json!({ "usernames": names, "excludeBannedUsers": true }))?;
    Ok(v.get("data")
        .and_then(|d| d.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|u| Some((u.get("id")?.as_u64()?, u.get("name")?.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default())
}

/// PNG bytes of a user's avatar picture.
pub fn fetch_avatar(user_id: u64, kind: AvatarKind, size: u32) -> Result<Vec<u8>, String> {
    let size = size.min(kind.max_size());
    let url = format!("https://thumbnails.roblox.com/v1/users/{}?userIds={user_id}&size={size}x{size}&format=Png&isCircular=false", kind.endpoint());
    let v = get_json(&url, None)?;
    let item = v.get("data").and_then(|d| d.as_array()).and_then(|a| a.first()).ok_or("No picture for this user.")?;
    let state = item.get("state").and_then(|s| s.as_str()).unwrap_or("");
    let img = item.get("imageUrl").and_then(|s| s.as_str()).filter(|s| !s.is_empty());
    match img {
        Some(u) if state == "Completed" => get_bytes(u, |_| {}),
        _ if state == "Pending" => Err("Roblox is still rendering this picture. Try again in a few seconds.".into()),
        _ => Err(format!("Roblox could not render this picture ({state}).")),
    }
}

// ---------- mesh → OBJ ----------

#[derive(Debug, Default, PartialEq)]
pub struct Mesh {
    pub pos: Vec<[f32; 3]>,
    pub norm: Vec<[f32; 3]>,
    pub uv: Vec<[f32; 2]>,
    pub faces: Vec<[u32; 3]>,
}

struct Rd<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Rd<'a> {
    fn need(&self, n: usize) -> Result<(), String> {
        if self.i + n > self.b.len() {
            Err("Mesh file ends early.".into())
        } else {
            Ok(())
        }
    }
    fn u8(&mut self) -> Result<u8, String> {
        self.need(1)?;
        self.i += 1;
        Ok(self.b[self.i - 1])
    }
    fn u16(&mut self) -> Result<u16, String> {
        self.need(2)?;
        let v = u16::from_le_bytes([self.b[self.i], self.b[self.i + 1]]);
        self.i += 2;
        Ok(v)
    }
    fn u32(&mut self) -> Result<u32, String> {
        self.need(4)?;
        let v = u32::from_le_bytes(self.b[self.i..self.i + 4].try_into().unwrap());
        self.i += 4;
        Ok(v)
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        self.need(n)?;
        self.i += n;
        Ok(())
    }
}

fn read_verts(r: &mut Rd, m: &mut Mesh, n: usize, size: usize) -> Result<(), String> {
    if size < 32 {
        return Err("Unsupported vertex layout.".into());
    }
    r.need(n.checked_mul(size).ok_or("Mesh too large.")?)?;
    for _ in 0..n {
        let start = r.i;
        m.pos.push([r.f32()?, r.f32()?, r.f32()?]);
        m.norm.push([r.f32()?, r.f32()?, r.f32()?]);
        m.uv.push([r.f32()?, r.f32()?]);
        r.i = start + size;
    }
    Ok(())
}

fn read_faces(r: &mut Rd, n: usize, nverts: usize) -> Result<Vec<[u32; 3]>, String> {
    r.need(n.checked_mul(12).ok_or("Mesh too large.")?)?;
    let mut f = Vec::with_capacity(n);
    for _ in 0..n {
        let t = [r.u32()?, r.u32()?, r.u32()?];
        if t.iter().any(|&i| i as usize >= nverts) {
            return Err("Mesh face points past the vertex list.".into());
        }
        f.push(t);
    }
    Ok(f)
}

/// Keeps only the highest level of detail when LOD offsets are present.
fn first_lod(faces: Vec<[u32; 3]>, lods: &[u32]) -> Vec<[u32; 3]> {
    if lods.len() >= 2 {
        let (a, b) = (lods[0] as usize, lods[1] as usize);
        if a < b && b <= faces.len() {
            return faces[a..b].to_vec();
        }
    }
    faces
}

/// Parses Roblox .mesh files: versions 1.x text, 2–5 binary, and 6/7 when the
/// geometry is stored uncompressed. Compressed (Draco) geometry is not supported.
pub fn parse_mesh(b: &[u8]) -> Result<Mesh, String> {
    let nl = b.iter().position(|&c| c == b'\n').ok_or("Not a mesh file.")?;
    let header = std::str::from_utf8(&b[..nl]).map_err(|_| "Not a mesh file.")?.trim().to_string();
    let ver = header.strip_prefix("version ").ok_or("Not a mesh file.")?;
    let body = &b[nl + 1..];
    let major: u32 = ver.split('.').next().and_then(|s| s.parse().ok()).ok_or("Unknown mesh version.")?;
    match major {
        1 => parse_mesh_v1(body, ver == "1.00"),
        2 | 3 | 4 | 5 => {
            let mut r = Rd { b: body, i: 0 };
            let mut m = Mesh::default();
            match major {
                2 | 3 => {
                    let hsize = r.u16()? as usize;
                    let vsize = r.u8()? as usize;
                    let _fsize = r.u8()?;
                    let (mut nlod, mut lodsize) = (0usize, 4usize);
                    if major == 3 {
                        lodsize = r.u16()? as usize;
                        nlod = r.u16()? as usize;
                    }
                    let nv = r.u32()? as usize;
                    let nf = r.u32()? as usize;
                    r.i = hsize;
                    read_verts(&mut r, &mut m, nv, vsize)?;
                    let faces = read_faces(&mut r, nf, nv)?;
                    let mut lods = Vec::new();
                    for _ in 0..nlod {
                        let s = r.i;
                        lods.push(r.u32()?);
                        r.i = s + lodsize.max(4);
                    }
                    m.faces = first_lod(faces, &lods);
                }
                _ => {
                    let hsize = r.u16()? as usize;
                    let _lod_type = r.u16()?;
                    let nv = r.u32()? as usize;
                    let nf = r.u32()? as usize;
                    let nlod = r.u16()? as usize;
                    let nbones = r.u16()? as usize;
                    r.i = hsize;
                    read_verts(&mut r, &mut m, nv, 40)?;
                    if nbones > 0 {
                        r.skip(nv * 8)?; // skinning
                    }
                    let faces = read_faces(&mut r, nf, nv)?;
                    let mut lods = Vec::new();
                    for _ in 0..nlod {
                        lods.push(r.u32()?);
                    }
                    m.faces = first_lod(faces, &lods);
                }
            }
            Ok(m)
        }
        6 | 7 => parse_mesh_chunked(body),
        _ => Err(format!("Mesh version {ver} is not supported yet.")),
    }
}

fn parse_mesh_v1(body: &[u8], half_scale: bool) -> Result<Mesh, String> {
    let text = std::str::from_utf8(body).map_err(|_| "Bad text mesh.")?;
    let mut lines = text.lines();
    let nf: usize = lines.next().and_then(|l| l.trim().parse().ok()).ok_or("Bad text mesh.")?;
    let data: String = lines.collect::<Vec<_>>().join("");
    let nums: Vec<f32> = data
        .split(|c| c == '[' || c == ']' || c == ',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().parse::<f32>().map_err(|_| "Bad text mesh."))
        .collect::<Result<_, _>>()?;
    if nums.len() < nf * 27 {
        return Err("Text mesh ends early.".into());
    }
    let mut m = Mesh::default();
    let s = if half_scale { 0.5 } else { 1.0 };
    for v in 0..nf * 3 {
        let o = v * 9;
        m.pos.push([nums[o] * s, nums[o + 1] * s, nums[o + 2] * s]);
        m.norm.push([nums[o + 3], nums[o + 4], nums[o + 5]]);
        m.uv.push([nums[o + 6], nums[o + 7]]);
    }
    for f in 0..nf as u32 {
        m.faces.push([f * 3, f * 3 + 1, f * 3 + 2]);
    }
    Ok(m)
}

fn parse_mesh_chunked(body: &[u8]) -> Result<Mesh, String> {
    let mut r = Rd { b: body, i: 0 };
    let mut mesh: Option<Mesh> = None;
    let mut lods: Vec<u32> = Vec::new();
    while r.i + 16 <= body.len() {
        let name = String::from_utf8_lossy(&body[r.i..r.i + 8]).trim_end_matches('\0').to_string();
        r.i += 8;
        let version = r.u32()?;
        let size = r.u32()? as usize;
        r.need(size)?;
        let start = r.i;
        match (name.as_str(), version) {
            ("COREMESH", 1) => {
                let mut m = Mesh::default();
                let nv = r.u32()? as usize;
                read_verts(&mut r, &mut m, nv, 40)?;
                let nf = r.u32()? as usize;
                m.faces = read_faces(&mut r, nf, nv)?;
                mesh = Some(m);
            }
            ("COREMESH", _) => return Err("This mesh uses compressed geometry, which rokit cannot convert to OBJ yet. The original .mesh file is saved.".into()),
            ("LODS", 1) => {
                let _lod_type = r.u16()?;
                let _hq = r.u8()?;
                let n = r.u32()? as usize;
                for _ in 0..n {
                    lods.push(r.u32()?);
                }
            }
            _ => {}
        }
        r.i = start + size;
    }
    let mut m = mesh.ok_or("No geometry found in this mesh.")?;
    m.faces = first_lod(std::mem::take(&mut m.faces), &lods);
    Ok(m)
}

/// Pure: Wavefront OBJ text for a mesh.
pub fn mesh_to_obj(m: &Mesh, name: &str) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(m.pos.len() * 80);
    let _ = writeln!(s, "# Exported by rokit\no {}", name.replace(char::is_whitespace, "_"));
    for p in &m.pos {
        let _ = writeln!(s, "v {} {} {}", p[0], p[1], p[2]);
    }
    for t in &m.uv {
        let _ = writeln!(s, "vt {} {}", t[0], 1.0 - t[1]);
    }
    for n in &m.norm {
        let _ = writeln!(s, "vn {} {} {}", n[0], n[1], n[2]);
    }
    for f in &m.faces {
        let (a, b, c) = (f[0] + 1, f[1] + 1, f[2] + 1);
        let _ = writeln!(s, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri_verts(out: &mut Vec<u8>, size: usize) {
        for (i, p) in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].iter().enumerate() {
            let start = out.len();
            for v in p.iter().chain([0.0f32, 0.0, 1.0].iter()).chain([i as f32 * 0.5, 0.25].iter()) {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.resize(start + size, 0);
        }
    }
    fn faces(out: &mut Vec<u8>) {
        for i in [0u32, 1, 2] {
            out.extend_from_slice(&i.to_le_bytes());
        }
    }

    #[test]
    fn ids_from_text() {
        let t = "123 https://www.roblox.com/catalog/456/Cool-Hat, https://create.roblox.com/store/asset/789/x \
                 rbxassetid://42 https://www.roblox.com/library/1001/Thing https://assetdelivery.roblox.com/v1/asset/?id=55 hello 123";
        assert_eq!(parse_asset_ids(t), [123, 456, 789, 42, 1001, 55]);
    }

    #[test]
    fn users_from_text() {
        let (ids, names) = parse_users("1 Roblox, @builderman https://www.roblox.com/users/156/profile x!");
        assert_eq!(ids, [1, 156]);
        assert_eq!(names, ["Roblox", "builderman"]);
    }

    #[test]
    fn cookie_cleaning() {
        assert_eq!(clean_cookie(" .ROBLOSECURITY=abc123; path=/ "), "abc123");
        assert_eq!(clean_cookie("\"abc\""), "abc");
    }

    #[test]
    fn sniffing() {
        assert_eq!(sniff_ext(b"OggS....", None), "ogg");
        assert_eq!(sniff_ext(b"ID3\x03", Some(3)), "mp3");
        assert_eq!(sniff_ext(b"\x89PNG\r\n", None), "png");
        assert_eq!(sniff_ext(b"version 4.00\n", None), "mesh");
        assert_eq!(sniff_ext(b"<roblox!\x89\xff", Some(9)), "rbxl");
        assert_eq!(sniff_ext(b"<roblox!\x89\xff", Some(10)), "rbxm");
        assert_eq!(sniff_ext(b"<roblox xmlns", None), "rbxmx");
        assert_eq!(sniff_ext(b"????", Some(24)), "rbxm");
        assert_eq!(sniff_ext(b"????", None), "bin");
    }

    #[test]
    fn delivery_shapes() {
        let v1: Value = serde_json::json!({"location": "https://c.rbxcdn.com/x", "assetTypeId": 3});
        assert_eq!(parse_delivery(&v1), Ok(("https://c.rbxcdn.com/x".into(), Some(3))));
        let v2: Value = serde_json::json!({"locations": [{"assetFormat": "source", "location": "https://c.rbxcdn.com/y"}], "assetTypeId": 4});
        assert_eq!(parse_delivery(&v2), Ok(("https://c.rbxcdn.com/y".into(), Some(4))));
        let e: Value = serde_json::json!({"errors": [{"code": 409, "message": "User is not authorized to access Asset."}]});
        assert_eq!(parse_delivery(&e), Err("User is not authorized to access Asset.".into()));
    }

    #[test]
    fn credentials_stay_on_roblox() {
        assert!(is_roblox_host("https://assetdelivery.roblox.com/v2/assetId/1"));
        assert!(is_roblox_host("https://apis.roblox.com/x"));
        assert!(!is_roblox_host("https://c3.rbxcdn.com/abc"));
        assert!(!is_roblox_host("https://roblox.com.evil.test/"));
        assert!(!is_roblox_host("http://apis.roblox.com/"));
        assert!(get_json("https://example.com/", Some(&Auth::ApiKey("k".into()))).is_err());
    }

    #[test]
    fn names() {
        assert_eq!(safe_name("Cool: Hat/2?"), "Cool_ Hat_2_");
        assert_eq!(safe_name("..."), "asset");
        assert_eq!(asset_type_name(3), "Audio");
    }

    #[test]
    fn mesh_v1_text() {
        let src = b"version 1.00\n1\n[2,0,0][0,0,1][0,0,0][0,2,0][0,0,1][1,0,0][0,0,2][0,0,1][0,1,0]";
        let m = parse_mesh(src).unwrap();
        assert_eq!(m.pos, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        assert_eq!(m.faces, [[0, 1, 2]]);
    }

    #[test]
    fn mesh_v2_binary() {
        let mut b = b"version 2.00\n".to_vec();
        b.extend_from_slice(&12u16.to_le_bytes());
        b.push(36);
        b.push(12);
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        tri_verts(&mut b, 36);
        faces(&mut b);
        let m = parse_mesh(&b).unwrap();
        assert_eq!(m.pos.len(), 3);
        assert_eq!(m.pos[1], [1.0, 0.0, 0.0]);
        assert_eq!(m.uv[2], [1.0, 0.25]);
        assert_eq!(m.faces, [[0, 1, 2]]);
        let obj = mesh_to_obj(&m, "tri");
        assert!(obj.contains("v 1 0 0"));
        assert!(obj.contains("vt 1 0.75"));
        assert!(obj.contains("f 1/1/1 2/2/2 3/3/3"));
    }

    #[test]
    fn mesh_v4_binary_with_lods() {
        let mut b = b"version 4.00\n".to_vec();
        b.extend_from_slice(&24u16.to_le_bytes()); // header size
        b.extend_from_slice(&0u16.to_le_bytes()); // lod type
        b.extend_from_slice(&3u32.to_le_bytes()); // verts
        b.extend_from_slice(&2u32.to_le_bytes()); // faces
        b.extend_from_slice(&3u16.to_le_bytes()); // lods
        b.extend_from_slice(&0u16.to_le_bytes()); // bones
        b.extend_from_slice(&0u32.to_le_bytes()); // bone names size
        b.extend_from_slice(&0u16.to_le_bytes()); // subsets
        b.push(0);
        b.push(0);
        tri_verts(&mut b, 40);
        faces(&mut b);
        faces(&mut b);
        for o in [0u32, 1, 2] {
            b.extend_from_slice(&o.to_le_bytes());
        }
        let m = parse_mesh(&b).unwrap();
        assert_eq!(m.faces.len(), 1, "only the highest LOD is kept");
    }

    #[test]
    fn mesh_v7_chunks() {
        let mut core = Vec::new();
        core.extend_from_slice(&3u32.to_le_bytes());
        tri_verts(&mut core, 40);
        core.extend_from_slice(&1u32.to_le_bytes());
        faces(&mut core);
        let mut b = b"version 7.00\n".to_vec();
        b.extend_from_slice(b"COREMESH");
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&(core.len() as u32).to_le_bytes());
        b.extend_from_slice(&core);
        let m = parse_mesh(&b).unwrap();
        assert_eq!(m.faces, [[0, 1, 2]]);
        // compressed geometry is reported, not misread
        let mut c = b"version 7.00\nCOREMESH".to_vec();
        c.extend_from_slice(&2u32.to_le_bytes());
        c.extend_from_slice(&4u32.to_le_bytes());
        c.extend_from_slice(&[0, 0, 0, 0]);
        assert!(parse_mesh(&c).unwrap_err().contains("compressed"));
    }

    #[test]
    fn mesh_rejects_garbage() {
        assert!(parse_mesh(b"hello").is_err());
        assert!(parse_mesh(b"version 2.00\n\x0c\x00").is_err());
    }
}
