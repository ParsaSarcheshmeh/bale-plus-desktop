import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  BadgeCheck,
  CheckCheck,
  CreditCard,
  LogOut,
  Moon,
  Paperclip,
  Play,
  Receipt,
  RefreshCw,
  Reply,
  Search,
  Send,
  ShieldCheck,
  Smartphone,
  Sun,
  Wallet,
  X,
} from 'lucide-react';
import { LoginView } from './components/LoginView';
import { PrivacyDrawer } from './components/PrivacyDrawer';
import appIcon from './assets/app-icon.png';
import type { ChatDialog, ChatMessage, PrivacySnapshot, StoredSession } from './types';

const FOLDERS = [
  { id: 'all', label: 'همه' },
  { id: 'private', label: 'شخصی' },
  { id: 'group', label: 'گروه‌ها' },
  { id: 'channel', label: 'کانال‌ها' },
  { id: 'bot', label: 'ربات‌ها' },
];

const QUICK_REACTIONS = ['❤️', '👍', '🔥', '👏', '🛡️'];

export function App() {
  const [session, setSession] = useState<StoredSession | null>(null);
  const [dialogs, setDialogs] = useState<ChatDialog[]>([]);
  const [activeId, setActiveId] = useState<string>('');
  const [folder, setFolder] = useState<string>('all');
  const [search, setSearch] = useState<string>('');
  const [draft, setDraft] = useState<string>('');
  const [replyTo, setReplyTo] = useState<string | null>(null);
  const [theme, setTheme] = useState<'light' | 'dark'>('light');
  const [privacy, setPrivacy] = useState<PrivacySnapshot | null>(null);
  const [showPrivacy, setShowPrivacy] = useState(false);
  const [toast, setToast] = useState<string>('');
  const messagesEndRef = useRef<HTMLDivElement>(null);

  const showToast = (msg: string) => {
    setToast(msg);
    setTimeout(() => setToast(''), 2800);
  };

  useEffect(() => {
    (async () => {
      const [s, p] = await Promise.all([
        invoke<StoredSession>('get_session_info'),
        invoke<PrivacySnapshot>('get_privacy_snapshot'),
      ]);
      setSession(s);
      setPrivacy(p);
      const t = s.theme === 'dark' ? 'dark' : 'light';
      setTheme(t);
      document.documentElement.setAttribute('data-theme', t);
      if (s.mode) {
        const list = await invoke<ChatDialog[]>('get_dialogs');
        setDialogs(list);
        if (list.length > 0) setActiveId(list[0].id);
      }
    })();
  }, []);

  const filteredDialogs = useMemo(() => {
    return dialogs.filter((d) => {
      if (folder !== 'all' && d.category !== folder) return false;
      if (search.trim()) {
        const q = search.trim().toLowerCase();
        return d.title.toLowerCase().includes(q) || d.last_message.toLowerCase().includes(q);
      }
      return true;
    });
  }, [dialogs, folder, search]);

  const activeChat = useMemo(
    () => dialogs.find((d) => d.id === activeId) ?? filteredDialogs[0] ?? null,
    [dialogs, activeId, filteredDialogs]
  );

  useEffect(() => {
    messagesEndRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [activeChat?.id, activeChat?.messages.length]);

  const selectChat = async (id: string) => {
    setActiveId(id);
    setDialogs((prev) => prev.map((x) => (x.id === id ? { ...x, unread: 0 } : x)));
    if (session?.mode === 'user') {
      try {
        const msgs = await invoke<ChatMessage[]>('get_chat_history', { chatId: id });
        setDialogs((prev) => prev.map((x) => (x.id === id ? { ...x, messages: msgs } : x)));
      } catch (e) {
        showToast(String(e));
      }
    }
  };

  const toggleTheme = async () => {
    const next = theme === 'light' ? 'dark' : 'light';
    setTheme(next);
    document.documentElement.setAttribute('data-theme', next);
    await invoke('save_theme_pref', { theme: next });
  };

  const handleAuthenticated = async (displayName: string, mode: string, preloaded?: ChatDialog[]) => {
    const [s, p] = await Promise.all([
      invoke<StoredSession>('get_session_info'),
      invoke<PrivacySnapshot>('get_privacy_snapshot'),
    ]);
    setSession({ ...s, display_name: displayName, mode });
    setPrivacy(p);
    const list = preloaded ?? (await invoke<ChatDialog[]>('get_dialogs'));
    setDialogs(list);
    if (list.length > 0) setActiveId(list[0].id);
    showToast(`خوش آمدید، ${displayName}`);
  };

  const handleSend = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeChat || !draft.trim()) return;
    const text = draft.trim();
    setDraft('');
    const currentReply = replyTo;
    setReplyTo(null);
    try {
      const msg = await invoke<ChatMessage>('send_chat_message', {
        chatId: activeChat.id,
        text,
        replyTo: currentReply,
      });
      setDialogs((prev) =>
        prev.map((d) =>
          d.id === activeChat.id
            ? { ...d, last_message: msg.text, last_time: msg.time, messages: [...d.messages, msg] }
            : d
        )
      );
      const p = await invoke<PrivacySnapshot>('get_privacy_snapshot');
      setPrivacy(p);
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleReaction = async (messageId: string, emoji: string) => {
    if (!activeChat) return;
    const next = await invoke<ChatDialog[]>('toggle_reaction', {
      chatId: activeChat.id,
      messageId,
      emoji,
    });
    setDialogs(next);
  };

  const handleRefresh = async () => {
    const list = await invoke<ChatDialog[]>('get_dialogs');
    setDialogs(list);
    const p = await invoke<PrivacySnapshot>('get_privacy_snapshot');
    setPrivacy(p);
    showToast('پیام‌ها با سپر حریم خصوصی همگام‌سازی شدند');
  };

  const handleLogout = async () => {
    await invoke('wipe_local_data');
    const s = await invoke<StoredSession>('get_session_info');
    setSession(s);
    setDialogs([]);
    setShowPrivacy(false);
  };

  if (!session || !session.mode) {
    return <LoginView onAuthenticated={handleAuthenticated} />;
  }

  return (
    <div className="bale-app">
      {/* Right-hand RTL Sidebar */}
      <aside className="sidebar">
        <div className="sidebar-top">
          <div className="brand-bar">
            <div className="brand-left">
              <img src={appIcon} alt="Bale" className="brand-mini-icon" style={{ background: 'transparent' }} />
              <div>
                <div className="brand-name">بله</div>
                <div style={{ fontSize: '0.68rem', color: 'var(--text-muted)' }}>
                  {session.display_name || 'نشست امن'}
                </div>
              </div>
            </div>
            <div style={{ display: 'flex', alignItems: 'center', gap: 4 }}>
              <button className="shield-chip" onClick={() => setShowPrivacy(true)}>
                <ShieldCheck size={14} />
                <span>{privacy?.blocked_count ?? 0} مسدود</span>
              </button>
              <button className="icon-btn" onClick={toggleTheme} title="تغییر پوسته">
                {theme === 'light' ? <Moon size={16} /> : <Sun size={16} />}
              </button>
              <button className="icon-btn" onClick={handleLogout} title="خروج امن">
                <LogOut size={16} />
              </button>
            </div>
          </div>

          <div className="search-box">
            <Search size={16} />
            <input
              placeholder="جستجو در گفتگوها، کانال‌ها و خدمات..."
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
          </div>
        </div>

        {/* Bale Banking & Services Bar */}
        <div className="bale-services-strip">
          <button className="service-pill" onClick={() => showToast('انتقال کارت‌به‌کارت مستقیم بدون ردیاب')}>
            <CreditCard size={15} color="var(--bale-primary)" />
            <span>کارت به کارت</span>
          </button>
          <button className="service-pill" onClick={() => showToast('خرید شارژ و بسته اینترنت')}>
            <Smartphone size={15} color="var(--bale-primary)" />
            <span>شارژ و بسته</span>
          </button>
          <button className="service-pill" onClick={() => showToast('استعلام و پرداخت قبوض')}>
            <Receipt size={15} color="var(--bale-primary)" />
            <span>قبض</span>
          </button>
          <button className="service-pill" onClick={() => showToast('کیف پول امن بله')}>
            <Wallet size={15} color="var(--bale-primary)" />
            <span>کیف پول</span>
          </button>
        </div>

        <div className="folder-tabs">
          {FOLDERS.map((f) => (
            <button
              key={f.id}
              className={`folder-pill ${folder === f.id ? 'active' : ''}`}
              onClick={() => setFolder(f.id)}
            >
              {f.label}
            </button>
          ))}
        </div>

        <div className="dialog-list">
          {filteredDialogs.map((d) => (
            <div
              key={d.id}
              className={`dialog-row ${activeChat?.id === d.id ? 'active' : ''}`}
              onClick={() => selectChat(d.id)}
            >
              <div className="avatar-circle" style={{ background: d.avatar_color }}>
                {d.avatar_initials}
                {d.online && <span className="online-dot" />}
              </div>
              <div className="dialog-meta">
                <div className="dialog-title-row">
                  <span className="dialog-title">
                    {d.title}
                    {d.verified && <BadgeCheck size={14} color="var(--bale-primary)" />}
                  </span>
                  <span className="dialog-time">{d.last_time}</span>
                </div>
                <div className="dialog-preview-row">
                  <span className="dialog-preview">{d.last_message}</span>
                  {d.unread > 0 && <span className="unread-badge">{d.unread}</span>}
                </div>
              </div>
            </div>
          ))}
        </div>
      </aside>

      {/* Main Chat Canvas */}
      <main className="chat-stage">
        {activeChat ? (
          <>
            <header className="chat-header">
              <div className="chat-header-info">
                <div
                  className="avatar-circle"
                  style={{ width: 42, height: 42, borderRadius: 14, background: activeChat.avatar_color }}
                >
                  {activeChat.avatar_initials}
                </div>
                <div>
                  <div className="chat-header-title">
                    <span>{activeChat.title}</span>
                    {activeChat.verified && <BadgeCheck size={15} color="var(--bale-primary)" />}
                  </div>
                  <div className="chat-header-sub">
                    {activeChat.subtitle} • {privacy?.ghost_mode ? 'حالت روح فعال' : 'وضعیت عادی'}
                  </div>
                </div>
              </div>
              <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                <button className="icon-btn" onClick={handleRefresh} title="همگام‌سازی">
                  <RefreshCw size={17} />
                </button>
                <button className="shield-chip" onClick={() => setShowPrivacy(true)}>
                  <ShieldCheck size={14} />
                  <span>۰ تله‌متری</span>
                </button>
              </div>
            </header>

            <div className="messages-scroll">
              {activeChat.messages.map((m) => (
                <div key={m.id} className={`msg-row ${m.outgoing ? 'outgoing' : 'incoming'}`}>
                  <div className="msg-bubble">
                    {!m.outgoing && <div className="msg-sender">{m.sender}</div>}
                    {m.reply_to && <div className="msg-reply-box">{m.reply_to}</div>}

                    {m.is_voice && (
                      <div className="voice-bar">
                        <button
                          className="voice-play-btn"
                          onClick={() => showToast(`پخش پیام صوتی (${m.voice_duration || '0:15'})`)}
                        >
                          <Play size={14} fill="#fff" />
                        </button>
                        <div className="voice-waves">
                          {[8, 16, 12, 20, 14, 9, 18, 22, 13, 17, 10, 15].map((h, idx) => (
                            <span key={idx} style={{ height: h }} />
                          ))}
                        </div>
                        <span style={{ fontSize: '0.72rem', color: 'var(--text-secondary)' }}>
                          {m.voice_duration || '0:15'}
                        </span>
                      </div>
                    )}

                    <div className="msg-text">{m.text}</div>

                    <div className="msg-footer">
                      {m.reactions.length > 0 && (
                        <div className="reaction-row">
                          {m.reactions.map((r) => (
                            <button
                              key={r.emoji}
                              className={`reaction-chip ${r.me ? 'me' : ''}`}
                              onClick={() => handleReaction(m.id, r.emoji)}
                            >
                              <span>{r.emoji}</span>
                              <span>{r.count}</span>
                            </button>
                          ))}
                        </div>
                      )}
                      <span className="msg-time-status">
                        {m.time}
                        {m.outgoing && <CheckCheck size={14} color="var(--bale-primary)" />}
                      </span>
                    </div>
                  </div>

                  <div className="quick-react-bar">
                    {QUICK_REACTIONS.map((em) => (
                      <button key={em} className="quick-react-btn" onClick={() => handleReaction(m.id, em)}>
                        {em}
                      </button>
                    ))}
                    <button
                      className="quick-react-btn"
                      onClick={() => setReplyTo(m.text.slice(0, 60))}
                      title="پاسخ"
                    >
                      <Reply size={12} />
                    </button>
                  </div>
                </div>
              ))}
              <div ref={messagesEndRef} />
            </div>

            <form className="composer-wrap" onSubmit={handleSend}>
              {replyTo && (
                <div className="reply-banner">
                  <span>پاسخ به: {replyTo}</span>
                  <button
                    type="button"
                    className="icon-btn"
                    style={{ width: 24, height: 24 }}
                    onClick={() => setReplyTo(null)}
                  >
                    <X size={14} />
                  </button>
                </div>
              )}
              <div className="composer-row">
                <button
                  type="button"
                  className="icon-btn"
                  onClick={() => showToast('انتخاب فایل امن بدون متادیتای ردیابی')}
                  title="پیوست فایل"
                >
                  <Paperclip size={19} />
                </button>
                <input
                  className="composer-input"
                  placeholder="پیام خود را بنویسید..."
                  value={draft}
                  onChange={(e) => setDraft(e.target.value)}
                />
                <button type="submit" className="send-fab" aria-label="ارسال">
                  <Send size={18} />
                </button>
              </div>
            </form>
          </>
        ) : (
          <div style={{ margin: 'auto', color: 'var(--text-secondary)' }}>یک گفتگو را انتخاب کنید</div>
        )}
      </main>

      {showPrivacy && privacy && (
        <PrivacyDrawer
          snapshot={privacy}
          onClose={() => setShowPrivacy(false)}
          onRefresh={setPrivacy}
          onWiped={handleLogout}
        />
      )}

      {toast && <div className="toast-banner">{toast}</div>}
    </div>
  );
}

export default App;
