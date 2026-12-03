import { useEffect, useState } from "react";
import { api, platform } from "../api";
import type { User } from "../types";
import { useStore } from "../store";
import { Modal, Sheet } from "./ui";
import { IClose, ILogin } from "../icons";

export default function LoginModal() {
  const { loginOpen, setLoginOpen, setUser, toast } = useStore();
  const [mode, setMode] = useState<"login" | "register">("login");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [email, setEmail] = useState("");
  const [savePw, setSavePw] = useState(true);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  /* 已保存账号（credentials.json）：打开登录框时查一次，有保存就给一键登录入口，
     密码只在 Rust 侧用（api_auto_relogin），不回传前端。 */
  const [savedName, setSavedName] = useState<string | null>(null);
  const [quickBusy, setQuickBusy] = useState(false);

  useEffect(() => {
    if (!loginOpen) return;
    api.credStatus()
      .then((s) => {
        if (s.saved && s.username) {
          setSavedName(s.username);
          setUsername((u) => u || (s.username as string));
        } else setSavedName(null);
      })
      .catch(() => setSavedName(null));
  }, [loginOpen]);

  /* 用保存的账号密码一键登录：这是用户主动点的登录，清掉「退出后不自动
     登录」标记（与手动提交一致），之后掉线自动重登恢复工作。 */
  const quickLogin = async () => {
    setQuickBusy(true);
    setErr("");
    try {
      const res = await api.autoRelogin();
      try { localStorage.removeItem("hghub_no_autologin"); } catch { /* ignore */ }
      setUser(res.user as User);
      setLoginOpen(false);
      toast(`欢迎回来，${(res.user as User)?.nickname || savedName || ""}`, "ok");
    } catch (e) {
      setErr(`保存的账号密码登录失败：${(e as Error).message || "未知错误"}，请手动输入`);
    } finally {
      setQuickBusy(false);
    }
  };

  const submit = async () => {
    if (!username.trim() || !password) { setErr("请输入账号与密码"); return; }
    setBusy(true);
    setErr("");
    try {
      const res = mode === "login"
        ? await api.login(username.trim(), password)
        : await api.register(username.trim(), password, email.trim());
      /* 保存账号密码（本地 credentials.json）：勾选则存、未勾选则清掉旧的；
         存了之后启动校验判定过期时会自动重登。手动登录成功同时解除
         「退出后不自动登录」标记（见 store 的手工退出逻辑）。 */
      try { localStorage.removeItem("hghub_no_autologin"); } catch { /* ignore */ }
      if (savePw) { api.credSave(username.trim(), password).catch(() => {}); }
      else { api.credClear().catch(() => {}); }
      setUser(res.user as User);
      setPassword("");
      setLoginOpen(false);
      toast(mode === "login" ? `欢迎回来，${(res.user as User)?.nickname || username}` : "注册成功", "ok");
    } catch (e) {
      setErr((e as Error).message || "操作失败");
    } finally {
      setBusy(false);
    }
  };

  /* 移动端用底部抽屉，桌面端用居中弹窗 */
  const body = (
    <div className="p-5">
      <div className="flex items-center gap-2 mb-3">
        <span className="w-8 h-8 rounded-(--r-sm) bg-pc text-on-pc flex items-center justify-center"><ILogin size={16} /></span>
        <span className="text-[15px] font-bold text-on">{mode === "login" ? "登录 HGhub" : "注册 HGhub"}</span>
        <button onClick={() => setLoginOpen(false)} className="ml-auto w-7 h-7 rounded-full bg-s4 flex items-center justify-center text-mut pressable">
          <IClose size={13} />
        </button>
      </div>

      <div className="flex bg-s4 rounded-(--r-ctl) p-1 mb-3">
        {([["login", "登录"], ["register", "注册"]] as const).map(([k, l]) => (
          <button key={k} onClick={() => { setMode(k); setErr(""); }}
            className={`flex-1 h-8 rounded-(--r-ctl) text-[12px] font-semibold pressable ${mode === k ? "bg-primary text-on-primary" : "text-mut"}`}>{l}</button>
        ))}
      </div>

      {mode === "login" && savedName && (
        <div className="mb-3 rounded-(--r-sm) bg-s4 p-3">
          <div className="text-[12px] text-mut mb-2">已保存账号 <span className="text-on font-semibold">{savedName}</span>，可直接登录：</div>
          <button onClick={quickLogin} disabled={quickBusy || busy}
            className="w-full h-9 rounded-(--r-ctl) bg-primary text-on-primary text-[12.5px] font-bold pressable disabled:opacity-60">
            {quickBusy ? "登录中…" : "用保存的账号一键登录"}
          </button>
          <div className="text-[10.5px] text-dim mt-2">或在下方手动输入账号密码。</div>
        </div>
      )}

      <div className="flex flex-col gap-2.5">
        <input value={username} onChange={(e) => setUsername(e.target.value)} placeholder="账号"
          className="h-10 px-3.5 rounded-(--r-sm) bg-s4 text-[13px] text-on placeholder-mut outline-none focus:ring-2 focus:ring-[var(--p-primary)]" />
        <input value={password} onChange={(e) => setPassword(e.target.value)} type="password" placeholder="密码"
          onKeyDown={(e) => { if (e.key === "Enter") submit(); }}
          className="h-10 px-3.5 rounded-(--r-sm) bg-s4 text-[13px] text-on placeholder-mut outline-none focus:ring-2 focus:ring-[var(--p-primary)]" />
        {mode === "register" && (
          <input value={email} onChange={(e) => setEmail(e.target.value)} placeholder="邮箱（可选）"
            className="h-10 px-3.5 rounded-(--r-sm) bg-s4 text-[13px] text-on placeholder-mut outline-none focus:ring-2 focus:ring-[var(--p-primary)]" />
        )}
        {err && <div className="text-[11.5px] text-danger">{err}</div>}
        <button onClick={() => setSavePw((v) => !v)} className="flex items-center gap-2 pressable text-left">
          <span className={`w-4 h-4 rounded-[5px] flex items-center justify-center text-[10px] ${savePw ? "bg-primary text-on-primary" : "bg-s2 text-transparent border border-[var(--border)]"}`}>✓</span>
          <span className="text-[12px] text-mut">保存账号密码，掉线后自动重新登录</span>
        </button>
        <button onClick={submit} disabled={busy}
          className="h-10 rounded-(--r-ctl) bg-primary text-on-primary text-[13px] font-bold pressable disabled:opacity-60">
          {busy ? "处理中…" : mode === "login" ? "登录" : "注册并登录"}
        </button>
      </div>
      <p className="text-[10.5px] text-dim mt-3 leading-relaxed">
        使用黄果短剧官网账号登录。勾选保存后，账号密码只存本机配置文件（credentials.json），登录态失效时自动重登；不勾选则不保存。
      </p>
    </div>
  );

  return platform === "android"
    ? <Sheet open={loginOpen} onClose={() => setLoginOpen(false)}>{body}</Sheet>
    : <Modal open={loginOpen} onClose={() => setLoginOpen(false)} width={360}>{body}</Modal>;
}