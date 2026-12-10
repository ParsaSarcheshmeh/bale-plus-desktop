import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  ArrowDown,
  BadgeCheck,
  CheckCheck,
  Copy,
  CreditCard,
  Download,
  LogOut,
  Moon,
  Paperclip,
  Play,
  Receipt,
  RefreshCw,
  Reply,
  Search,
  Send,
  Settings,
  ShieldCheck,
  Smartphone,
  Smile,
  Sun,
  Wallet,
  X,
} from 'lucide-react';
import { LoginView } from './components/LoginView';
import { MediaBubble } from './components/MediaBubble';
import { PrivacyDrawer } from './components/PrivacyDrawer';
import { SettingsModal } from './components/SettingsModal';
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
const EMOJI_PALETTE = ['😀', '😂', '🥹', '😍', '🙏', '🔥', '👏', '❤️', '💚', '🎉', '✨', '🛡️', '👍', '👌', '🤔', '📌'];

function playSubtlePop() {
  try {
    const ctx = new AudioContext();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(520, ctx.currentTime);
    osc.frequency.exponentialRampToValueAtTime(760, ctx.currentTime + 0.06);
    gain.gain.setValueAtTime(0.03, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + 0.08);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start();
    osc.stop(ctx.currentTime + 0.08);
  } catch {
    // AudioContext optional
  }
}

export function App() {
  const [session, setSession] = useState<StoredSession | null>(null);
  const [dialogs, setDialogs] = useState<ChatDialog[]>([]);
  const [activeId, setActiveId] = useState<string>('');
  const [folder, setFolder] = useState<string>('all');
  const [search, setSearch] = useState<string>('');
  const [chatSearchOpen, setChatSearchOpen] = useState(false);
  const [chatSearchQuery, setChatSearchQuery] = useState('');
  const [draft, setDraft] = useState<string>('');
  const [replyTo, setReplyTo] = useState<string | null>(null);
  const [theme, setTheme] = useState<'light' | 'dark'>('light');
  const [privacy, setPrivacy] = useState<PrivacySnapshot | null>(null);
  const [showPrivacy, setShowPrivacy] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [showEmojis, setShowEmojis] = useState(false);
  const [loadingChat, setLoadingChat] = useState(false);
  const [showScrollBottom, setShowScrollBottom] = useState(false);
  const [lightbox, setLightbox] = useState<{ src: string; name: string } | null>(null);
  const [toast, setToast] = useState<string>('');
  const messagesEndRef = useRef<HTMLDivElement>(null);
  const scrollWrapRef = useRef<HTMLDivElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const activeIdRef = useRef<string>('');

  activeIdRef.current = activeId;

  const showToast = (msg: string) => {
    setToast(msg);
    setTimeout(() => setToast(''), 2800);
  };

  const applyPrefsToRoot = (s: StoredSession) => {
    const t = s.theme === 'dark' ? 'dark' : 'light';
    setTheme(t);
    document.documentElement.setAttribute('data-theme', t);
    document.documentElement.style.setProperty('--bale-primary', s.prefs.accent_color || '#00a884');
    document.documentElement.style.setProperty('--bale-primary-deep', s.prefs.accent_color || '#008f6f');
    document.documentElement.style.setProperty('--msg-font-size', `${s.prefs.font_size || 14}px`);
    document.documentElement.style.setProperty('--bubble-radius', `${s.prefs.bubble_radius || 16}px`);
  };

  useEffect(() => {
    (async () => {
      const [s, p] = await Promise.all([
        invoke<StoredSession>('get_session_info'),
        invoke<PrivacySnapshot>('get_privacy_snapshot'),
      ]);
      setSession(s);
      setPrivacy(p);
      applyPrefsToRoot(s);
      if (s.mode) {
        const list = await invoke<ChatDialog[]>('get_dialogs');
        setDialogs(list);
        if (list.length > 0) {
          setActiveId(list[0].id);
          if (s.mode === 'user') {
            setLoadingChat(true);
            try {
              const msgs = await invoke<ChatMessage[]>('get_chat_history', { chatId: list[0].id });
              setDialogs((prev) => prev.map((x) => (x.id === list[0].id ? { ...x, messages: msgs } : x)));
            } finally {
              setLoadingChat(false);
            }
          }
        }
      }
    })();

    const unlistenPromise = listen('bale:ws-push', async () => {
      const current = activeIdRef.current;
      const list = await invoke<ChatDialog[]>('get_dialogs').catch(() => null);
      if (list) setDialogs(list);
      if (current) {
        const msgs = await invoke<ChatMessage[]>('get_chat_history', { chatId: current }).catch(() => null);
        if (msgs) {
          setDialogs((prev) => prev.map((x) => (x.id === current ? { ...x, messages: msgs } : x)));
        }
      }
    });

    return () => {
      void unlistenPromise.then((u) => u());
    };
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

  const visibleMessages = useMemo(() => {
    if (!activeChat) return [];
    if (!chatSearchQuery.trim()) return activeChat.messages;
    const q = chatSearchQuery.trim().toLowerCase();
    return activeChat.messages.filter(
      (m) => m.text.toLowerCase().includes(q) || (m.media?.file_name.toLowerCase().includes(q) ?? false)
    );
  }, [activeChat, chatSearchQuery]);

  useEffect(() => {
    messagesEndRef.current?.scrollIntoView({ behavior: 'auto' });
  }, [activeChat?.id, activeChat?.messages.length]);

  const selectChat = async (id: string) => {
    setActiveId(id);
    setChatSearchOpen(false);
    setChatSearchQuery('');
    setDialogs((prev) => prev.map((x) => (x.id === id ? { ...x, unread: 0 } : x)));
    if (session?.mode === 'user') {
      setLoadingChat(true);
      try {
        const msgs = await invoke<ChatMessage[]>('get_chat_history', { chatId: id });
        setDialogs((prev) => prev.map((x) => (x.id === id ? { ...x, messages: msgs } : x)));
      } catch (e) {
        showToast(String(e));
      } finally {
        setLoadingChat(false);
      }
    }
  };

  const toggleTheme = async () => {
    const next = theme === 'light' ? 'dark' : 'light';
    setTheme(next);
    document.documentElement.setAttribute('data-theme', next);
    await invoke('save_theme_pref', { theme: next });
    if (session) setSession({ ...session, theme: next });
  };

  const handleAuthenticated = async (displayName: string, mode: string, preloaded?: ChatDialog[]) => {
    const [s, p] = await Promise.all([
      invoke<StoredSession>('get_session_info'),
      invoke<PrivacySnapshot>('get_privacy_snapshot'),
    ]);
    const nextS = { ...s, display_name: displayName, mode };
    setSession(nextS);
    setPrivacy(p);
    applyPrefsToRoot(nextS);
    const list = preloaded ?? (await invoke<ChatDialog[]>('get_dialogs'));
    setDialogs(list);
    if (list.length > 0) {
      await selectChat(list[0].id);
    }
    showToast(`خوش آمدید، ${displayName}`);
  };

  const handleSend = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeChat || !draft.trim()) return;
    const text = draft.trim();
    setDraft('');
    setShowEmojis(false);
    const currentReply = replyTo;
    setReplyTo(null);
    try {
      const msg = await invoke<ChatMessage>('send_chat_message', {
        chatId: activeChat.id,
        text,
        replyTo: currentReply,
      });
      if (session?.prefs.sound_enabled) playSubtlePop();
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

  const handleFileChosen = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file || !activeChat) return;
    if (file.size > 15 * 1024 * 1024) {
      showToast('حداکثر حجم ارسال سریع ۱۵ مگابایت است');
      return;
    }
    const reader = new FileReader();
    reader.onload = async () => {
      const result = String(reader.result || '');
      const base64Data = result.includes(',') ? result.split(',')[1] : result;
      try {
        showToast(`در حال ارسال ${file.name}...`);
        const msg = await invoke<ChatMessage>('send_bale_file', {
          chatId: activeChat.id,
          fileName: file.name,
          mimeType: file.type || 'application/octet-stream',
          base64Data,
          caption: draft.trim(),
        });
        setDraft('');
        if (session?.prefs.sound_enabled) playSubtlePop();
        setDialogs((prev) =>
          prev.map((d) =>
            d.id === activeChat.id
              ? { ...d, last_message: `📎 ${file.name}`, last_time: msg.time, messages: [...d.messages, msg] }
              : d
          )
        );
      } catch (err) {
        showToast(String(err));
      }
    };
    reader.readAsDataURL(file);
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
    if (activeChat && session?.mode === 'user') {
      const msgs = await invoke<ChatMessage[]>('get_chat_history', { chatId: activeChat.id });
      setDialogs((prev) => prev.map((x) => (x.id === activeChat.id ? { ...x, messages: msgs } : x)));
    }
    const p = await invoke<PrivacySnapshot>('get_privacy_snapshot');
    setPrivacy(p);
    showToast('گفتگوها همگام‌سازی شدند');
  };

  const handleLogout = async () => {
    await invoke('wipe_local_data');
    const s = await invoke<StoredSession>('get_session_info');
    setSession(s);
    setDialogs([]);
    setShowPrivacy(false);
    setShowSettings(false);
  };

  if (!session || !session.mode) {
    return <LoginView onAuthenticated={handleAuthenticated} />;
  }

  const wallpaperClass = `wallpaper-${session.prefs.wallpaper || 'clean'}`;

  return (
    <div className={`bale-app ${session.prefs.compact_mode ? 'compact' : ''}`}>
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
            <div style={{ display: 'flex', alignItems: 'center', gap: 3 }}>
              <button className="shield-chip" onClick={() => setShowPrivacy(true)} title="سپر حریم خصوصی">
                <ShieldCheck size={14} />
                <span>{privacy?.blocked_count ?? 0}</span>
              </button>
              <button className="icon-btn" onClick={() => setShowSettings(true)} title="تنظیمات و شخصی‌سازی">
                <Settings size={16} />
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

      <main className={`chat-stage ${wallpaperClass}`}>
        {activeChat ? (
          <>
            <header className="chat-header">
              <div className="chat-header-info">
                <div
                  className="avatar-circle"
                  style={{ width: 40, height: 40, borderRadius: 12, background: activeChat.avatar_color }}
                >
                  {activeChat.avatar_initials}
                </div>
                <div>
                  <div className="chat-header-title">
                    <span>{activeChat.title}</span>
                    {activeChat.verified && <BadgeCheck size={15} color="var(--bale-primary)" />}
                  </div>
                  <div className="chat-header-sub">
                    <span className="live-dot" />
                    {activeChat.subtitle} • {privacy?.ghost_mode ? 'حالت روح فعال' : 'وضعیت عادی'}
                  </div>
                </div>
              </div>
              <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                <button className="icon-btn" onClick={() => setChatSearchOpen((v) => !v)} title="جستجو در این گفتگو">
                  <Search size={17} />
                </button>
                <button className="icon-btn" onClick={handleRefresh} title="همگام‌سازی">
                  <RefreshCw size={17} />
                </button>
                <button className="shield-chip" onClick={() => setShowPrivacy(true)}>
                  <ShieldCheck size={14} />
                  <span>۰ تله‌متری</span>
                </button>
              </div>
            </header>

            {chatSearchOpen && (
              <div className="inchat-search-bar">
                <Search size={15} color="var(--text-muted)" />
                <input
                  placeholder="جستجو در پیام‌های این گفتگو..."
                  value={chatSearchQuery}
                  onChange={(e) => setChatSearchQuery(e.target.value)}
                  autoFocus
                />
                <button className="icon-btn" style={{ width: 28, height: 28 }} onClick={() => { setChatSearchOpen(false); setChatSearchQuery(''); }}>
                  <X size={15} />
                </button>
              </div>
            )}

            <div
              className="messages-scroll"
              ref={scrollWrapRef}
              onScroll={(e) => {
                const el = e.currentTarget;
                setShowScrollBottom(el.scrollHeight - el.scrollTop - el.clientHeight > 220);
              }}
            >
              {loadingChat ? (
                <div className="skeleton-stack">
                  <div className="skeleton-bubble" style={{ width: '52%' }} />
                  <div className="skeleton-bubble out" style={{ width: '40%' }} />
                  <div className="skeleton-bubble" style={{ width: '64%' }} />
                </div>
              ) : (
                visibleMessages.map((m) => (
                  <div key={m.id} className={`msg-row ${m.outgoing ? 'outgoing' : 'incoming'}`}>
                    <div className="msg-bubble">
                      {!m.outgoing && <div className="msg-sender">{m.sender}</div>}
                      {m.reply_to && <div className="msg-reply-box">{m.reply_to}</div>}

                      {m.media && (
                        <MediaBubble
                          media={m.media}
                          autoLoad={session.prefs.auto_load_media}
                          onOpenLightbox={(src, name) => setLightbox({ src, name })}
                          onToast={showToast}
                        />
                      )}

                      {m.is_voice && !m.media && (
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

                      {m.text && <div className="msg-text">{m.text}</div>}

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
                      <button className="quick-react-btn" onClick={() => setReplyTo(m.text.slice(0, 60) || 'رسانه')} title="پاسخ">
                        <Reply size={12} />
                      </button>
                      {m.text && (
                        <button
                          className="quick-react-btn"
                          onClick={() => {
                            void navigator.clipboard.writeText(m.text);
                            showToast('متن پیام کپی شد');
                          }}
                          title="کپی"
                        >
                          <Copy size={12} />
                        </button>
                      )}
                    </div>
                  </div>
                ))
              )}
              <div ref={messagesEndRef} />
            </div>

            {showScrollBottom && (
              <button
                className="scroll-bottom-btn"
                onClick={() => messagesEndRef.current?.scrollIntoView({ behavior: 'smooth' })}
                title="پرش به آخرین پیام"
              >
                <ArrowDown size={18} />
              </button>
            )}

            <form className="composer-wrap" onSubmit={handleSend}>
              {showEmojis && (
                <div className="emoji-popover">
                  {EMOJI_PALETTE.map((em) => (
                    <button key={em} type="button" className="emoji-btn" onClick={() => setDraft((d) => d + em)}>
                      {em}
                    </button>
                  ))}
                </div>
              )}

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
                <input
                  type="file"
                  ref={fileInputRef}
                  style={{ display: 'none' }}
                  onChange={handleFileChosen}
                />
                <button
                  type="button"
                  className="icon-btn"
                  onClick={() => fileInputRef.current?.click()}
                  title="پیوست فایل یا تصویر"
                >
                  <Paperclip size={19} />
                </button>
                <button
                  type="button"
                  className="icon-btn"
                  onClick={() => setShowEmojis((v) => !v)}
                  title="شکلک‌ها"
                >
                  <Smile size={19} />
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

      {showSettings && privacy && (
        <SettingsModal
          session={session}
          privacy={privacy}
          theme={theme}
          onClose={() => setShowSettings(false)}
          onToggleTheme={toggleTheme}
          onUpdateSession={(nextS) => {
            setSession(nextS);
            applyPrefsToRoot(nextS);
          }}
          onUpdatePrivacy={setPrivacy}
          onOpenPrivacyDrawer={() => setShowPrivacy(true)}
          onLogout={handleLogout}
        />
      )}

      {lightbox && (
        <div className="lightbox-backdrop" onClick={() => setLightbox(null)}>
          <div className="lightbox-card" onClick={(e) => e.stopPropagation()}>
            <div className="lightbox-bar">
              <span>{lightbox.name}</span>
              <div style={{ display: 'flex', gap: 8 }}>
                <a href={lightbox.src} download={lightbox.name} className="icon-btn" style={{ color: '#fff' }}>
                  <Download size={18} />
                </a>
                <button className="icon-btn" style={{ color: '#fff' }} onClick={() => setLightbox(null)}>
                  <X size={18} />
                </button>
              </div>
            </div>
            <img src={lightbox.src} alt={lightbox.name} className="lightbox-img" />
          </div>
        </div>
      )}

      {toast && <div className="toast-banner">{toast}</div>}
    </div>
  );
}

export default App;
