//! 业务命令：登录 / 列表 / 详情 / 播放 / 互动。

use crate::net::{base, edge, user_edge};
use crate::session::{CredStore, SessionStore};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::State;

pub struct Api {
    pub session: SessionStore,
    pub creds: CredStore,
}

impl Api {
    pub fn new() -> Self {
        Self {
            session: SessionStore::new(),
            creds: CredStore::new(),
        }
    }

    fn token(&self) -> Option<String> {
        self.session.token()
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        let token = self.token();
        edge("GET", path, None, token.as_deref()).await
    }

    /// POST（游客也可调用，有登录态时带上 token）：新播放接口需要。
    async fn post(&self, path: &str, body: Option<Value>) -> Result<Value, String> {
        let token = self.token();
        edge("POST", path, body, token.as_deref()).await
    }

    async fn authed(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let token = self
            .token()
            .ok_or_else(|| "请先登录".to_string())?;
        user_edge(method, path, body, Some(&token)).await
    }

    /// 登录态 GET（me / 收藏列表）：直连 Bearer 已被站点拒绝，必须走加密通道。
    async fn uget(&self, path: &str) -> Result<Value, String> {
        let token = self.token();
        user_edge("GET", path, None, token.as_deref()).await
    }
}

/// 诊断用：把前端自检结果写到数据目录（与主程序同目录优先）debug.log
#[tauri::command]
pub async fn debug_log(app: tauri::AppHandle, msg: String) -> Result<(), String> {
    use tauri::Manager;
    let dir = crate::data_root(app.path().app_data_dir().ok());
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("debug.log");
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{}", msg);
    }
    Ok(())
}

/// 网络自检：系统代理 / DNS / 连通性快照，用于远程定位「打不开」。
#[tauri::command]
pub async fn net_diag() -> Result<Value, String> {
    Ok(crate::net::diagnose().await)
}

/* ───────────────────────── 线路（数据源） ───────────────────────── */

/// 当前线路 + 固定线路清单（镜像线路另外按需拉取）。
#[tauri::command]
pub async fn line_state() -> Result<Value, String> {
    Ok(json!({
        "base": base(),
        "default": crate::net::DEFAULT_BASE,
        "fixed": crate::lines::fixed(),
    }))
}

/// 手动切换线路：立即生效并落盘（下次启动沿用）。
#[tauri::command]
pub async fn line_set(url: String) -> Result<String, String> {
    crate::net::set_base(&url)
}

/// 从地址发布页抓镜像线路（只在用户点开「线路」时调用）。
#[tauri::command]
pub async fn line_mirrors() -> Result<Value, String> {
    // 用户手动点「刷新 / 打开线路」时重新读一次系统代理：代理软件开关过之后旧客户端会卡死
    crate::net::refresh_client();
    crate::lines::mirrors().await
}

/// 可达性探测：只报结果，不做自动检查 / 自动切换。
#[tauri::command]
pub async fn line_probe(urls: Vec<String>) -> Result<Value, String> {
    crate::net::refresh_client();
    Ok(crate::lines::probe(urls).await)
}

/* ───────────────────────── 更新检查 ───────────────────────── */

const REPO: &str = "Minireel/HGhub";

fn ver_parts(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split(['.', '-', '+'])
        .map(|s| s.trim().parse::<u64>().unwrap_or(0))
        .collect()
}

/// 只比较数字段：`v1.2.0` > `1.1.9`；解析不出的段按 0 处理。
fn is_newer(latest: &str, current: &str) -> bool {
    let (a, b) = (ver_parts(latest), ver_parts(current));
    for i in 0..a.len().max(b.len()) {
        let x = *a.get(i).unwrap_or(&0);
        let y = *b.get(i).unwrap_or(&0);
        if x != y {
            return x > y;
        }
    }
    false
}

/// 对比 GitHub Release 的 tag 与当前版本（未认证 60 次/小时/IP，够用）。
#[tauri::command]
pub async fn check_update() -> Result<Value, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = crate::net::client()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(12))
        .send()
        .await
        .map_err(|e| crate::net::err_text(&e))?;

    let status = resp.status();
    if status.as_u16() == 404 {
        // 还没发过 release
        return Ok(json!({
            "current": current, "latest": "", "has_update": false,
            "url": format!("https://github.com/{REPO}/releases"),
        }));
    }
    if !status.is_success() {
        return Err(format!("GitHub 返回 HTTP {status}"));
    }

    let v: Value = resp.json().await.map_err(|e| crate::net::err_text(&e))?;
    let tag = v.get("tag_name").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let html = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("https://github.com/{REPO}/releases"));
    let notes = v.get("body").and_then(|x| x.as_str()).unwrap_or("");

    Ok(json!({
        "current": current,
        "latest": tag.trim_start_matches(['v', 'V']).to_string(),
        "tag": tag,
        "has_update": !tag.is_empty() && is_newer(&tag, &current),
        "url": html,
        "name": v.get("name").and_then(|x| x.as_str()).unwrap_or(""),
        "published_at": v.get("published_at").and_then(|x| x.as_str()).unwrap_or(""),
        "notes": notes.chars().take(800).collect::<String>(),
    }))
}

/// 用系统默认浏览器打开链接（只允许 http/https）。
#[tauri::command]
pub async fn open_url(url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("只允许打开 http(s) 链接".to_string());
    }
    open_external(&url)
}

#[cfg(target_os = "windows")]
fn open_external(url: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW，别闪一下黑框
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn open_external(url: &str) -> Result<(), String> {
    std::process::Command::new("open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
fn open_external(url: &str) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
fn open_external(_url: &str) -> Result<(), String> {
    Err("移动端请手动在浏览器打开".to_string())
}

/* ───────────────────────── 会话 ───────────────────────── */

/// 探一条线路的业务接口是否可用（主页 200 不算数，必须 /api/videos 直连返回 status=1）。
async fn api_alive(base_url: &str) -> bool {
    let referer = format!("{base_url}/");
    match crate::net::client()
        .get(format!("{base_url}/api/videos"))
        .header("Accept", "application/json")
        .header("Referer", &referer)
        .timeout(Duration::from_secs(6))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => match r.json::<Value>().await {
            Ok(v) => v.get("status").and_then(|s| s.as_i64()) == Some(1),
            Err(_) => false,
        },
        _ => false,
    }
}

/// 保存的线路若已失效（镜像下线、网关 404 等），启动时回退到默认线路，
/// 避免用户卡在死线路上连首页都刷不出来。默认线路本身不探、不动。
async fn rescue_dead_line() {
    let cur = base();
    if cur == crate::net::DEFAULT_BASE {
        return;
    }
    if api_alive(&cur).await {
        return;
    }
    if api_alive(crate::net::DEFAULT_BASE).await {
        let _ = crate::net::set_base(crate::net::DEFAULT_BASE);
    }
}

#[tauri::command]
pub async fn app_boot(state: State<'_, Api>) -> Result<Value, String> {
    rescue_dead_line().await;
    Ok(json!({
        "user": state.session.user(),
        "logged_in": state.session.token().is_some(),
        "base": base(),
    }))
}

/// 账号密码登录的共用实现：手动登录与「掉线自动重登」走同一条路。
async fn do_password_login(api: &Api, username: String, password: String) -> Result<Value, String> {
    let data = user_edge(
        "POST",
        "/api/account/loginByPassword",
        Some(json!({ "username": username, "password": password })),
        None,
    )
    .await?;
    let token = data
        .get("token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "登录返回缺少 token".to_string())?
        .to_string();
    let user = data.get("user").cloned().unwrap_or(Value::Null);
    api.session.set(token, user.clone());
    Ok(json!({ "user": user }))
}

#[tauri::command]
pub async fn api_login(
    state: State<'_, Api>,
    username: String,
    password: String,
) -> Result<Value, String> {
    do_password_login(&state, username, password).await
}

/// 保存的账号密码状态：只回账号名与是否已保存，密码永不回传前端。
#[tauri::command]
pub async fn api_cred_status(state: State<'_, Api>) -> Result<Value, String> {
    Ok(json!({
        "saved": state.creds.username().is_some(),
        "username": state.creds.username(),
    }))
}

#[tauri::command]
pub async fn api_cred_save(
    state: State<'_, Api>,
    username: String,
    password: String,
) -> Result<Value, String> {
    state.creds.save(username, password);
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub async fn api_cred_clear(state: State<'_, Api>) -> Result<Value, String> {
    state.creds.clear();
    Ok(json!({ "ok": true }))
}

/// 用保存的账号密码自动重新登录（token 被站点作废、会话被判定过期时由前端调用）。
#[tauri::command]
pub async fn api_auto_relogin(state: State<'_, Api>) -> Result<Value, String> {
    let cred = state
        .creds
        .load()
        .ok_or_else(|| "未保存账号密码".to_string())?;
    do_password_login(&state, cred.username, cred.password).await
}

#[tauri::command]
pub async fn api_register(
    state: State<'_, Api>,
    username: String,
    password: String,
    email: String,
) -> Result<Value, String> {
    let mut body = json!({
        "username": username,
        "password": password,
        "confirm_password": password,
    });
    if !email.trim().is_empty() {
        body["email"] = json!(email);
    }
    let data = user_edge("POST", "/api/account/registerByPassword", Some(body), None).await?;
    let token = data
        .get("token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "注册返回缺少 token".to_string())?
        .to_string();
    let user = data.get("user").cloned().unwrap_or(Value::Null);
    state.session.set(token, user.clone());
    Ok(json!({ "user": user }))
}

#[tauri::command]
pub async fn api_logout(state: State<'_, Api>) -> Result<Value, String> {
    let token = state.token();
    let _ = user_edge("POST", "/api/account/logout", None, token.as_deref()).await;
    state.session.clear();
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub async fn api_me(state: State<'_, Api>) -> Result<Value, String> {
    let me = state.uget("/api/account/me").await?;
    if let Some(user) = state.session.token() {
        state.session.set(user, me.clone());
    }
    Ok(me)
}

/* ───────────────────────── 列表 ───────────────────────── */

#[tauri::command]
pub async fn api_feed(state: State<'_, Api>, page: u32, size: u32) -> Result<Value, String> {
    state
        .get(&format!("/api/videos?page={page}&size={size}"))
        .await
}

/// 站点频道注册表（与官网同步的分类来源；内容是否下线由各分类接口决定）。
#[tauri::command]
pub async fn api_site_categories(state: State<'_, Api>) -> Result<Value, String> {
    state.get("/api/site/categories/video").await
}

/// 官网首页策展数据：banners / featured（精选推荐）/ latest（最近上新）/ cate_rec / topic_rec（专题推荐）。
#[tauri::command]
pub async fn api_home(state: State<'_, Api>) -> Result<Value, String> {
    state.get("/api/home").await
}

/// 首页板块的分页列表：kind = latest（最近上新）| recommends（精选推荐）。站点固定每页 20 条，不收 size。
#[tauri::command]
pub async fn api_home_list(state: State<'_, Api>, kind: String, page: u32) -> Result<Value, String> {
    let kind = match kind.as_str() {
        "recommends" => "recommends",
        _ => "latest",
    };
    state.get(&format!("/api/home/{kind}?page={page}")).await
}

/// 黄果原创：视频列表按 is_original=1 过滤（与官网 /original/ 专页同源）。
#[tauri::command]
pub async fn api_original(state: State<'_, Api>, page: u32, size: u32) -> Result<Value, String> {
    state
        .get(&format!("/api/videos?is_original=1&sort=new&page={page}&size={size}"))
        .await
}

/// 专题列表（专题推荐「全部」页）。
#[tauri::command]
pub async fn api_topics(state: State<'_, Api>, page: u32, size: u32) -> Result<Value, String> {
    state.get(&format!("/api/topics?page={page}&size={size}")).await
}

/// 专题详情：{ topic, videos: { items, pagination }, related }，按 slug 取、videos 分页。
#[tauri::command]
pub async fn api_topic(
    state: State<'_, Api>,
    slug: String,
    page: u32,
    size: u32,
) -> Result<Value, String> {
    state
        .get(&format!("/api/topics/{slug}?page={page}&size={size}"))
        .await
}

#[tauri::command]
pub async fn api_category(
    state: State<'_, Api>,
    cate: String,
    page: u32,
    size: u32,
) -> Result<Value, String> {
    state
        .get(&format!(
            "/api/videos/category/{cate}?page={page}&size={size}"
        ))
        .await
}

#[tauri::command]
pub async fn api_rank(state: State<'_, Api>, kind: String) -> Result<Value, String> {
    let kind = match kind.as_str() {
        "recommend" | "potential" => kind,
        _ => "hot".to_string(),
    };
    state.get(&format!("/api/ranks/{kind}")).await
}

#[tauri::command]
pub async fn api_search(
    state: State<'_, Api>,
    q: String,
    page: u32,
    size: u32,
) -> Result<Value, String> {
    let encoded: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
    state
        .get(&format!("/api/search?q={encoded}&page={page}&size={size}"))
        .await
}

#[tauri::command]
pub async fn api_posts(state: State<'_, Api>, page: u32, size: u32) -> Result<Value, String> {
    state
        .get(&format!("/api/posts?page={page}&size={size}"))
        .await
}

#[tauri::command]
pub async fn api_post(state: State<'_, Api>, id: i64) -> Result<Value, String> {
    state.get(&format!("/api/posts/{id}")).await
}

/* ───────────────────────── 详情 / 播放 ───────────────────────── */

#[tauri::command]
pub async fn api_video(state: State<'_, Api>, id: i64) -> Result<Value, String> {
    state.get(&format!("/api/videos/{id}")).await
}

#[tauri::command]
/// 新版播放接口返回 `streams.{main,hevc,preview}`，旧接口的 `video_url` 现在恒为空串。
/// 这里把新字段回填到 `video_url` / `video_url_hevc`，前端和自检继续按原字段取流。
fn normalize_play_info(info: &mut Value) {
    fn non_empty(v: Option<&Value>) -> Option<String> {
        v.and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }
    let main = non_empty(info.get("streams").and_then(|s| s.get("main")));
    let hevc = non_empty(info.get("streams").and_then(|s| s.get("hevc")));
    let Some(obj) = info.as_object_mut() else { return };
    for (field, stream) in [("video_url", main), ("video_url_hevc", hevc)] {
        if let Some(url) = stream {
            if non_empty(obj.get(field)).is_none() {
                obj.insert(field.into(), json!(url));
            }
        }
    }
}

fn has_play_url(info: &Value) -> bool {
    info.get("video_url")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.is_empty())
}

#[tauri::command]
pub async fn api_play(state: State<'_, Api>, id: i64, ep: u32) -> Result<Value, String> {
    // 优先走新接口；失败或没有可用地址时再退回旧接口，两者都不行就返回新接口的结果/错误。
    let primary = state
        .post(&format!("/api/videos/{id}/episodes/{ep}/playback"), Some(json!({})))
        .await
        .map(|mut info| {
            normalize_play_info(&mut info);
            info
        });
    if let Ok(info) = &primary {
        if has_play_url(info) {
            return primary;
        }
    }
    match state
        .get(&format!("/api/videos/{id}/play?ep={ep}&page_texts=0"))
        .await
    {
        Ok(mut legacy) => {
            normalize_play_info(&mut legacy);
            if has_play_url(&legacy) || primary.is_err() {
                Ok(legacy)
            } else {
                primary
            }
        }
        Err(_) => primary,
    }
}

/* ───────────────────────── 评论 / 互动 ───────────────────────── */

#[tauri::command]
pub async fn api_comments(
    state: State<'_, Api>,
    id: i64,
    ep: u32,
    page: u32,
    size: u32,
) -> Result<Value, String> {
    state
        .get(&format!(
            "/api/videos/{id}/comments?ep={ep}&page={page}&size={size}"
        ))
        .await
}

#[tauri::command]
pub async fn api_comment_send(
    state: State<'_, Api>,
    id: i64,
    ep: u32,
    text: String,
    reply_id: Option<i64>,
) -> Result<Value, String> {
    let mut body = json!({ "text": text });
    let path = match reply_id {
        Some(rid) if rid > 0 => {
            body["reply_id"] = json!(rid);
            format!("/api/videos/{id}/comments")
        }
        _ => format!("/api/videos/{id}/comments?ep={ep}"),
    };
    state.authed("POST", &path, Some(body)).await
}

#[tauri::command]
pub async fn api_like(
    state: State<'_, Api>,
    id: i64,
    ep: u32,
    on: bool,
) -> Result<Value, String> {
    let method = if on { "POST" } else { "DELETE" };
    state
        .authed(method, &format!("/api/videos/{id}/like?ep={ep}"), None)
        .await
}

#[tauri::command]
pub async fn api_collect(
    state: State<'_, Api>,
    id: i64,
    on: bool,
) -> Result<Value, String> {
    let method = if on { "POST" } else { "DELETE" };
    state
        .authed(method, &format!("/api/videos/{id}/collect"), None)
        .await
}

/// 当前账号的收藏列表（分页，形状与其它列表接口一致）。
/// 未登录时上游返回 unauthorized 错误，前端据此回退本地收藏。
#[tauri::command]
pub async fn api_collects(state: State<'_, Api>, page: u32, size: u32) -> Result<Value, String> {
    state
        .uget(&format!("/api/users/me/collects?page={page}&size={size}"))
        .await
}

#[tauri::command]
pub async fn api_follow(
    state: State<'_, Api>,
    uid: i64,
    on: bool,
) -> Result<Value, String> {
    let method = if on { "POST" } else { "DELETE" };
    state
        .authed(method, &format!("/api/users/{uid}/follow"), None)
        .await
}

/* ───────────────────────── 本地缓存 ───────────────────────── */

#[tauri::command]
pub async fn cache_clear() -> Result<(), String> {
    crate::media::clear_caches();
    Ok(())
}

/* ───────────────────────── 吃瓜帖子互动 ───────────────────────── */

#[tauri::command]
pub async fn api_post_like(state: State<'_, Api>, id: i64, on: bool) -> Result<Value, String> {
    let method = if on { "POST" } else { "DELETE" };
    state
        .authed(method, &format!("/api/posts/{id}/like"), None)
        .await
}

#[tauri::command]
pub async fn api_post_collect(state: State<'_, Api>, id: i64, on: bool) -> Result<Value, String> {
    let method = if on { "POST" } else { "DELETE" };
    state
        .authed(method, &format!("/api/posts/{id}/collect"), None)
        .await
}

#[tauri::command]
pub async fn api_post_comments(
    state: State<'_, Api>,
    id: i64,
    page: u32,
    size: u32,
) -> Result<Value, String> {
    state
        .get(&format!("/api/posts/{id}/comments?page={page}&size={size}"))
        .await
}
#[cfg(test)]
mod tests {
    use super::{has_play_url, is_newer, normalize_play_info};
    use serde_json::json;

    #[test]
    fn new_playback_streams_fill_legacy_url_fields() {
        let mut info = json!({
            "video_url": "",
            "streams": {"main": "https://x/main.m3u8", "hevc": "https://x/hevc.m3u8", "preview": "https://x/p.m3u8"}
        });
        normalize_play_info(&mut info);
        assert_eq!(info["video_url"], "https://x/main.m3u8");
        assert_eq!(info["video_url_hevc"], "https://x/hevc.m3u8");
        assert!(has_play_url(&info));
    }

    #[test]
    fn existing_video_url_is_kept_and_empty_streams_stay_empty() {
        let mut keep = json!({"video_url": "https://old/a.m3u8", "streams": {"main": "https://x/main.m3u8"}});
        normalize_play_info(&mut keep);
        assert_eq!(keep["video_url"], "https://old/a.m3u8");

        let mut empty = json!({"video_url": "", "streams": {"main": ""}});
        normalize_play_info(&mut empty);
        assert!(!has_play_url(&empty));
        assert!(!has_play_url(&json!({"id": 1})));
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("v1.0.2", "1.0.1"));
        assert!(is_newer("v1.1", "1.0.9"));
        assert!(is_newer("1.0.10", "1.0.9"));
        assert!(!is_newer("v1.0.1", "1.0.1"));
        assert!(!is_newer("v0.9.9", "1.0.1"));
        assert!(!is_newer("", "1.0.1"));
    }
}
