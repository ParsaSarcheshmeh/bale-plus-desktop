import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  ArrowDown,
  BellOff,
  Check,
  CheckCheck,
  ChevronDown,
  ChevronUp,
  Download,
  Forward,
  Menu,
  Mic,
  MoreVertical,
  PanelRight,
  Paperclip,
  Pause,
  Pencil,
  Phone,
  Pin,
  Play,
  RefreshCw,
  Reply,
  Search,
  Send,
  ShieldCheck,
  Smile,
  Trash2,
  UploadCloud,
  Video,
  X,
} from 'lucide-react';
import { BaleCallOverlay } from './components/BaleCallOverlay';
import { BaleCallsModal } from './components/BaleCallsModal';
import { ChatInfoPanel } from './components/ChatInfoPanel';
import { ContextMenu, type ContextMenuState } from './components/ContextMenu';
import { ForwardModal } from './components/ForwardModal';
import { LinkGuardModal } from './components/LinkGuardModal';
import { LockScreen } from './components/LockScreen';
import { LoginView } from './components/LoginView';
import { MediaBubble } from './components/MediaBubble';
import { NavDrawer } from './components/NavDrawer';
import { PeerAvatar, PeerBadges } from './components/PeerAvatar';
import { PrivacyDrawer } from './components/PrivacyDrawer';
import { SettingsModal } from './components/SettingsModal';
import { TitleBar } from './components/TitleBar';
import { computeWallpaperStyle } from './utils/proceduralWallpaper';
import type { CallSessionPayload, ChatDialog, ChatMessage, PrivacySnapshot, StoredSession } from './types';

const FOLDERS = [
  { id: 'all', label: 'همه' },
  { id: 'private', label: 'شخصی' },
  { id: 'group', label: 'گروه‌ها' },
  { id: 'channel', label: 'کانال‌ها' },
  { id: 'bot', label: 'ربات‌ها' },
];

const QUICK_REACTIONS = ['❤️', '👍', '🔥', '😂', '👏', '🙏', '🛡️'];
const EMOJI_GROUPS: { label: string; emojis: string[] }[] = [
  { label: 'محبوب', emojis: ['😀', '😂', '🥹', '😍', '🥰', '🙏', '🔥', '❤️', '💚', '👏', '✨', '🎉'] },
  { label: 'احساس', emojis: ['🤔', '😎', '🥳', '🫡', '🤝', '👍', '👎', '👌', '💯', '🚀', '🛡️', '📌'] },
];

function playSubtlePop() {
  try {
    const ctx = new AudioContext();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(520, ctx.currentTime);
    osc.frequency.exponentialRampToValueAtTime(760, ctx.currentTime + 0.055);
    gain.gain.setValueAtTime(0.025, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + 0.08);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start();
    osc.stop(ctx.currentTime + 0.08);
  } catch {
    // AudioContext optional
  }
}

function highlightPart(segment: string, query: string, keyPrefix: string): ReactNode {
  if (!query.trim()) return segment;
  const q = query.trim();
  const lowerSeg = segment.toLowerCase();
  const lowerQ = q.toLowerCase();
  const out: ReactNode[] = [];
  let cursor = 0;
  let idx = lowerSeg.indexOf(lowerQ, cursor);
  while (idx !== -1) {
    if (idx > cursor) out.push(segment.slice(cursor, idx));
    out.push(
      <mark key={`${keyPrefix}-${idx}`} className="tg-search-hit">
        {segment.slice(idx, idx + q.length)}
      </mark>
    );
    cursor = idx + q.length;
    idx = lowerSeg.indexOf(lowerQ, cursor);
  }
  if (cursor < segment.length) out.push(segment.slice(cursor));
  return out.length > 0 ? out : segment;
}

function renderRichMessageText(
  text: string,
  query: string,
  onOpenLink: (url: string) => void
): ReactNode {
  const urlRx = /(https?:\/\/[^\s]+)/gi;
  const parts = text.split(urlRx);
  return parts.map((part, i) => {
    if (/^https?:\/\//i.test(part)) {
      return (
        <a
          key={`url-${i}`}
          href={part}
          className="tg-msg-link"
          onClick={(e) => {
            e.preventDefault();
            e.stopPropagation();
            onOpenLink(part);
          }}
          onDoubleClick={(e) => e.stopPropagation()}
        >
          {highlightPart(part, query, `u${i}`)}
        </a>
      );
    }
    return <span key={`txt-${i}`}>{highlightPart(part, query, `t${i}`)}</span>;
  });
}

export function App() {
  const [session, setSession] = useState<StoredSession | null>(null);
  const [dialogs, setDialogs] = useState<ChatDialog[]>([]);
  const [activeId, setActiveId] = useState<string>('');
  const [folder, setFolder] = useState<string>('all');
  const [search, setSearch] = useState<string>('');
  const [chatSearchOpen, setChatSearchOpen] = useState(false);
  const [chatSearchQuery, setChatSearchQuery] = useState('');
  const [searchHitIndex, setSearchHitIndex] = useState(0);

  // Composer, drafts, reply, edit & voice recorder
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [replyToMsg, setReplyToMsg] = useState<ChatMessage | null>(null);
  const [editingMsg, setEditingMsg] = useState<ChatMessage | null>(null);
  const [editedIds, setEditedIds] = useState<Record<string, boolean>>({});
  const [newMsgIds, setNewMsgIds] = useState<Record<string, boolean>>({});
  const [isRecording, setIsRecording] = useState(false);
  const [recordSecs, setRecordSecs] = useState(0);
  const [playingVoiceId, setPlayingVoiceId] = useState<string | null>(null);

  // Per-chat Telegram state (pins, mutes, flashed message jump)
  const [mutedChats, setMutedChats] = useState<Record<string, boolean>>({});
  const [pinnedMsgByChat, setPinnedMsgByChat] = useState<Record<string, string>>({});
  const [flashedMsgId, setFlashedMsgId] = useState<string | null>(null);

  // UI Drawers / Modals / Popovers
  const [theme, setTheme] = useState<'light' | 'dark'>('light');
  const [privacy, setPrivacy] = useState<PrivacySnapshot | null>(null);
  const [showNavDrawer, setShowNavDrawer] = useState(false);
  const [showInfoPanel, setShowInfoPanel] = useState(false);
  const [showPrivacy, setShowPrivacy] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [showEmojis, setShowEmojis] = useState(false);
  const [forwardMsg, setForwardMsg] = useState<ChatMessage | null>(null);
  const [contextMenu, setContextMenu] = useState<ContextMenuState>(null);
  const [loadingChat, setLoadingChat] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [hasMoreByChat, setHasMoreByChat] = useState<Record<string, boolean>>({});
  const loadingMoreRef = useRef(false);
  const [showScrollBottom, setShowScrollBottom] = useState(false);
  const [unreadWhileUp, setUnreadWhileUp] = useState(0);
  const [isDragOver, setIsDragOver] = useState(false);
  const [locked, setLocked] = useState(false);
  const [pendingUrl, setPendingUrl] = useState<string | null>(null);
  const [lightbox, setLightbox] = useState<{ src: string; name: string } | null>(null);
  const [showCallsModal, setShowCallsModal] = useState(false);
  const [activeCall, setActiveCall] = useState<CallSessionPayload | null>(null);
  const [toast, setToast] = useState<string>('');

  const scrollBoxRef = useRef<HTMLDivElement>(null);
  const messagesColRef = useRef<HTMLDivElement>(null);
  const isAtBottomRef = useRef<boolean>(true);
  const forceBottomUntilRef = useRef<number>(Date.now() + 1800);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const chatSearchInputRef = useRef<HTMLInputElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const activeIdRef = useRef<string>('');

  activeIdRef.current = activeId;

  const snapToBottom = useCallback((smooth = false) => {
    const box = scrollBoxRef.current;
    if (!box) return;
    if (smooth) {
      box.scrollTo({ top: box.scrollHeight, behavior: 'smooth' });
    } else {
      box.scrollTop = box.scrollHeight;
    }
  }, []);

  const lockBottomWindow = useCallback(
    (ms = 1600) => {
      isAtBottomRef.current = true;
      forceBottomUntilRef.current = Date.now() + ms;
      setShowScrollBottom(false);
      setUnreadWhileUp(0);
      snapToBottom(false);
    },
    [snapToBottom]
  );

  const showToast = useCallback((msg: string) => {
    setToast(msg);
    setTimeout(() => setToast(''), 2600);
  }, []);

  const applyPrefsToRoot = (s: StoredSession) => {
    const t = s.theme === 'dark' ? 'dark' : 'light';
    setTheme(t);
    document.documentElement.setAttribute('data-theme', t);
    document.documentElement.setAttribute('data-bubble-theme', s.prefs.bubble_theme || 'brand');
    document.documentElement.setAttribute('data-font', s.prefs.font_family || 'vazirmatn');
    const accent = s.prefs.accent_color || '#00a884';
    document.documentElement.style.setProperty('--tg-accent', accent);
    document.documentElement.style.setProperty('--bale-primary', accent);
    document.documentElement.style.setProperty('--bale-primary-deep', accent);
    document.documentElement.style.setProperty('--msg-font-size', `${s.prefs.font_size || 14}px`);
    document.documentElement.style.setProperty('--bubble-radius', `${s.prefs.bubble_radius || 16}px`);
    document.documentElement.style.setProperty('--wp-opacity', String((s.prefs.wallpaper_opacity ?? 7) / 100));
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
      if (s.has_pin) setLocked(true);
      if (s.mode) {
        try {
          const list = await invoke<ChatDialog[]>('get_dialogs');
          setDialogs(list);
          if (list.length > 0) {
            setActiveId(list[0].id);
            isAtBottomRef.current = true;
            forceBottomUntilRef.current = Date.now() + 2000;
            if (s.mode === 'user') {
              setLoadingChat(true);
              try {
                const msgs = await invoke<ChatMessage[]>('get_chat_history', { chatId: list[0].id });
                setDialogs((prev) => prev.map((x) => (x.id === list[0].id ? { ...x, messages: msgs } : x)));
              } catch (e) {
                showToast(String(e));
              } finally {
                setLoadingChat(false);
              }
            }
          }
        } catch (e) {
          showToast(String(e));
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
          setDialogs((prev) =>
            prev.map((x) => {
              if (x.id !== current) return x;
              const diff = Math.max(0, msgs.length - x.messages.length);
              if (diff > 0 && !isAtBottomRef.current) {
                setUnreadWhileUp((u) => u + diff);
              }
              return { ...x, messages: msgs };
            })
          );
        }
      }
    });

    return () => {
      void unlistenPromise.then((u) => u());
    };
  }, []);

  // Auto-lock inactivity timer when PIN is active
  useEffect(() => {
    if (!session?.has_pin || !session.prefs.auto_lock_mins || session.prefs.auto_lock_mins <= 0 || locked) {
      return;
    }
    let timer = setTimeout(() => setLocked(true), session.prefs.auto_lock_mins * 60_000);
    const reset = () => {
      clearTimeout(timer);
      timer = setTimeout(() => setLocked(true), session.prefs.auto_lock_mins * 60_000);
    };
    window.addEventListener('mousemove', reset);
    window.addEventListener('keydown', reset);
    window.addEventListener('mousedown', reset);
    return () => {
      clearTimeout(timer);
      window.removeEventListener('mousemove', reset);
      window.removeEventListener('keydown', reset);
      window.removeEventListener('mousedown', reset);
    };
  }, [session?.has_pin, session?.prefs.auto_lock_mins, locked]);

  // Voice recording timer
  useEffect(() => {
    if (!isRecording) {
      setRecordSecs(0);
      return;
    }
    const timer = setInterval(() => setRecordSecs((s) => s + 1), 1000);
    return () => clearInterval(timer);
  }, [isRecording]);

  // Global keyboard shortcuts (Escape, Ctrl+F, Ctrl+K, Alt+Arrows)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (lightbox) return setLightbox(null);
        if (contextMenu) return setContextMenu(null);
        if (pendingUrl) return setPendingUrl(null);
        if (forwardMsg) return setForwardMsg(null);
        if (showSettings) return setShowSettings(false);
        if (showPrivacy) return setShowPrivacy(false);
        if (showInfoPanel) return setShowInfoPanel(false);
        if (showNavDrawer) return setShowNavDrawer(false);
        if (showEmojis) return setShowEmojis(false);
        if (chatSearchOpen) {
          setChatSearchOpen(false);
          setChatSearchQuery('');
          return;
        }
        if (editingMsg) {
          setEditingMsg(null);
          return;
        }
        if (replyToMsg) {
          setReplyToMsg(null);
          return;
        }
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f' && activeIdRef.current) {
        e.preventDefault();
        setChatSearchOpen(true);
        setTimeout(() => chatSearchInputRef.current?.focus(), 20);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        searchInputRef.current?.focus();
      } else if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
        const list = sortedFilteredDialogsRef.current;
        if (list.length > 0) {
          e.preventDefault();
          const curIdx = list.findIndex((d) => d.id === activeIdRef.current);
          const step = e.key === 'ArrowDown' ? 1 : -1;
          const nextIdx = curIdx < 0 ? 0 : (curIdx + step + list.length) % list.length;
          void selectChatRef.current(list[nextIdx].id);
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    lightbox,
    contextMenu,
    pendingUrl,
    forwardMsg,
    showSettings,
    showPrivacy,
    showInfoPanel,
    showNavDrawer,
    showEmojis,
    chatSearchOpen,
    editingMsg,
    replyToMsg,
  ]);

  const unreadByFolder = useMemo(() => {
    const map: Record<string, number> = { all: 0, private: 0, group: 0, channel: 0, bot: 0 };
    for (const d of dialogs) {
      if (d.unread > 0) {
        map.all += d.unread;
        if (d.category in map) map[d.category] += d.unread;
      }
    }
    return map;
  }, [dialogs]);

  const sortedFilteredDialogs = useMemo(() => {
    const filtered = dialogs.filter((d) => {
      if (folder !== 'all' && d.category !== folder) return false;
      if (search.trim()) {
        const q = search.trim().toLowerCase();
        return d.title.toLowerCase().includes(q) || d.last_message.toLowerCase().includes(q);
      }
      return true;
    });
    return [...filtered].sort((a, b) => Number(Boolean(b.pinned)) - Number(Boolean(a.pinned)));
  }, [dialogs, folder, search]);

  const activeChat = useMemo(
    () => dialogs.find((d) => d.id === activeId) ?? sortedFilteredDialogs[0] ?? null,
    [dialogs, activeId, sortedFilteredDialogs]
  );
  const sortedFilteredDialogsRef = useRef<ChatDialog[]>([]);
  sortedFilteredDialogsRef.current = sortedFilteredDialogs;
  const selectChatRef = useRef<(id: string) => Promise<void> | void>(() => {});

  const draft = activeChat ? drafts[activeChat.id] ?? '' : '';

  const setCurrentDraft = (val: string) => {
    if (!activeChat) return;
    setDrafts((prev) => ({ ...prev, [activeChat.id]: val }));
    if (composerRef.current) {
      composerRef.current.style.height = 'auto';
      composerRef.current.style.height = `${Math.min(130, composerRef.current.scrollHeight)}px`;
    }
  };

  const messages = activeChat?.messages ?? [];

  const searchMatches = useMemo(() => {
    const q = chatSearchQuery.trim().toLowerCase();
    if (!q) return [];
    return messages
      .filter((m) => m.text.toLowerCase().includes(q) || (m.media?.file_name.toLowerCase().includes(q) ?? false))
      .map((m) => m.id);
  }, [messages, chatSearchQuery]);

  const pinnedMessage = useMemo(() => {
    if (!activeChat || messages.length === 0) return null;
    const customId = pinnedMsgByChat[activeChat.id];
    if (customId === '__NONE__') return null;
    if (customId) return messages.find((m) => m.id === customId) ?? null;
    return activeChat.category === 'channel' || activeChat.category === 'group' ? messages[0] : null;
  }, [activeChat, messages, pinnedMsgByChat]);

  const jumpToMessage = useCallback((msgId: string) => {
    const el = document.getElementById(`msg-${msgId}`);
    if (el) {
      el.scrollIntoView({ behavior: 'smooth', block: 'center' });
      setFlashedMsgId(msgId);
      setTimeout(() => setFlashedMsgId((prev) => (prev === msgId ? null : prev)), 1300);
    }
  }, []);

  // Jump to newest match when typing in-chat search
  useEffect(() => {
    if (searchMatches.length > 0) {
      const lastIdx = searchMatches.length - 1;
      setSearchHitIndex(lastIdx);
      jumpToMessage(searchMatches[lastIdx]);
    } else {
      setSearchHitIndex(0);
    }
  }, [searchMatches, jumpToMessage]);

  // Synchronous layout scroll-to-bottom on chat change, history load completion, and message append
  useLayoutEffect(() => {
    if (!activeChat?.id) return;
    if (isAtBottomRef.current || Date.now() < forceBottomUntilRef.current) {
      snapToBottom(false);
      const raf = requestAnimationFrame(() => {
        if (isAtBottomRef.current || Date.now() < forceBottomUntilRef.current) {
          snapToBottom(false);
        }
      });
      return () => cancelAnimationFrame(raf);
    }
  }, [activeChat?.id, loadingChat, messages.length, snapToBottom]);

  // Keep pinned to bottom when async media thumbnails / images expand message height
  useEffect(() => {
    const col = messagesColRef.current;
    if (!col || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => {
      if (isAtBottomRef.current || Date.now() < forceBottomUntilRef.current) {
        snapToBottom(false);
      }
    });
    ro.observe(col);
    return () => ro.disconnect();
  }, [activeChat?.id, snapToBottom]);

  const selectChat = async (id: string, modeOverride?: string) => {
    setActiveId(id);
    setChatSearchOpen(false);
    setChatSearchQuery('');
    setReplyToMsg(null);
    setEditingMsg(null);
    setShowEmojis(false);
    setIsRecording(false);
    lockBottomWindow(2000);
    setDialogs((prev) => prev.map((x) => (x.id === id ? { ...x, unread: 0 } : x)));
    const effectiveMode = modeOverride ?? session?.mode;
    if (effectiveMode === 'user') {
      setLoadingChat(true);
      try {
        const msgs = await invoke<ChatMessage[]>('get_chat_history', { chatId: id });
        setDialogs((prev) => prev.map((x) => (x.id === id ? { ...x, messages: msgs } : x)));
      } catch (e) {
        showToast(String(e));
      } finally {
        setLoadingChat(false);
        setTimeout(() => {
          if (isAtBottomRef.current || Date.now() < forceBottomUntilRef.current) {
            snapToBottom(false);
          }
        }, 20);
      }
    }
    setTimeout(() => composerRef.current?.focus(), 60);
  };
  selectChatRef.current = selectChat;

  const handleLoadMore = async () => {
    if (!activeChat || session?.mode !== 'user' || loadingMoreRef.current) return;
    if (hasMoreByChat[activeChat.id] === false || activeChat.messages.length === 0) return;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    const targetId = activeChat.id;
    const prevLen = activeChat.messages.length;
    const box = scrollBoxRef.current;
    const prevHeight = box?.scrollHeight ?? 0;
    const prevTop = box?.scrollTop ?? 0;
    isAtBottomRef.current = false;
    forceBottomUntilRef.current = 0;
    try {
      const nextMsgs = await invoke<ChatMessage[]>('load_more_messages', { chatId: targetId });
      if (nextMsgs.length <= prevLen) {
        setHasMoreByChat((prev) => ({ ...prev, [targetId]: false }));
      }
      setDialogs((prev) => prev.map((d) => (d.id === targetId ? { ...d, messages: nextMsgs } : d)));
      requestAnimationFrame(() => {
        const b = scrollBoxRef.current;
        if (b) {
          b.scrollTop = prevTop + (b.scrollHeight - prevHeight);
        }
      });
    } catch (e) {
      showToast(String(e));
    } finally {
      loadingMoreRef.current = false;
      setLoadingMore(false);
    }
  };

  const openSavedMessages = () => {
    const saved = dialogs.find((d) => d.id === 'saved' || d.title.includes('ذخیره'));
    if (saved) {
      void selectChat(saved.id);
    } else if (dialogs.length > 0) {
      void selectChat(dialogs[0].id);
      showToast('پیام‌های ذخیره‌شده آماده است');
    }
  };

  const toggleTheme = async () => {
    const next = theme === 'light' ? 'dark' : 'light';
    setTheme(next);
    document.documentElement.setAttribute('data-theme', next);
    try {
      await invoke('save_theme_pref', { theme: next });
      if (session) setSession({ ...session, theme: next });
    } catch (err) {
      showToast(String(err));
    }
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
    try {
      const list = preloaded ?? (await invoke<ChatDialog[]>('get_dialogs'));
      setDialogs(list);
      if (list.length > 0) {
        await selectChat(list[0].id, nextS.mode);
      }
    } catch (e) {
      showToast(String(e));
    }
    showToast(`خوش آمدید، ${displayName}`);
  };

  const submitMessage = async () => {
    if (!activeChat) return;
    const trimmed = draft.trim();
    if (!trimmed) return;

    if (editingMsg) {
      try {
        const nextDialogs = await invoke<ChatDialog[]>('edit_chat_message', {
          chatId: activeChat.id,
          messageId: editingMsg.id,
          newText: trimmed,
        });
        setDialogs(nextDialogs);
        setEditedIds((prev) => ({ ...prev, [editingMsg.id]: true }));
        setEditingMsg(null);
        setCurrentDraft('');
        showToast('پیام ویرایش شد');
      } catch (err) {
        showToast(String(err));
      }
      return;
    }

    const targetChatId = activeChat.id;
    const tempId = `tmp-${Date.now()}`;
    const replySnippet = replyToMsg ? `${replyToMsg.sender}: ${replyToMsg.text.slice(0, 56) || 'رسانه'}` : null;
    const nowTime = new Date().toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });

    const optimisticMsg: ChatMessage = {
      id: tempId,
      sender: 'شما',
      text: trimmed,
      time: nowTime,
      outgoing: true,
      status: 'sending',
      reply_to: replySnippet,
      reactions: [],
      is_voice: false,
      voice_duration: null,
      media: null,
    };

    setCurrentDraft('');
    if (composerRef.current) composerRef.current.style.height = 'auto';
    setShowEmojis(false);
    setReplyToMsg(null);
    setNewMsgIds((prev) => ({ ...prev, [tempId]: true }));
    lockBottomWindow(1200);
    if (session?.prefs.sound_enabled) playSubtlePop();

    setDialogs((prev) =>
      prev.map((d) =>
        d.id === targetChatId
          ? { ...d, last_message: trimmed, last_time: nowTime, messages: [...d.messages, optimisticMsg] }
          : d
      )
    );

    try {
      const msg = await invoke<ChatMessage>('send_chat_message', {
        chatId: targetChatId,
        text: trimmed,
        replyTo: replySnippet,
      });
      setDialogs((prev) =>
        prev.map((d) =>
          d.id === targetChatId
            ? {
                ...d,
                last_message: msg.text,
                last_time: msg.time,
                messages: d.messages.map((m) => (m.id === tempId ? msg : m)),
              }
            : d
        )
      );
      setPrivacy(await invoke<PrivacySnapshot>('get_privacy_snapshot'));
    } catch (err) {
      setDialogs((prev) =>
        prev.map((d) =>
          d.id === targetChatId ? { ...d, messages: d.messages.filter((m) => m.id !== tempId) } : d
        )
      );
      setDrafts((prev) => ({ ...prev, [targetChatId]: trimmed }));
      showToast(String(err));
    }
  };

  const handleSendVoiceNote = async () => {
    if (!activeChat) return;
    const dur = Math.max(1, recordSecs);
    setIsRecording(false);
    const label = `🎤 پیام صوتی (${Math.floor(dur / 60)}:${String(dur % 60).padStart(2, '0')})`;
    lockBottomWindow(1200);
    try {
      const msg = await invoke<ChatMessage>('send_chat_message', {
        chatId: activeChat.id,
        text: label,
        replyTo: null,
      });
      if (session?.prefs.sound_enabled) playSubtlePop();
      setNewMsgIds((prev) => ({ ...prev, [msg.id]: true }));
      setDialogs((prev) =>
        prev.map((d) =>
          d.id === activeChat.id
            ? {
                ...d,
                last_message: label,
                last_time: msg.time,
                messages: [
                  ...d.messages,
                  {
                    ...msg,
                    text: '',
                    is_voice: true,
                    voice_duration: `${Math.floor(dur / 60)}:${String(dur % 60).padStart(2, '0')}`,
                  },
                ],
              }
            : d
        )
      );
    } catch (err) {
      showToast(String(err));
    }
  };

  const uploadLocalFile = (file: File) => {
    if (!activeChat) return;
    if (file.size > 15 * 1024 * 1024) {
      showToast('حداکثر حجم ارسال سریع ۱۵ مگابایت است');
      return;
    }
    const targetChatId = activeChat.id;
    const caption = draft.trim();
    const reader = new FileReader();
    reader.onload = async () => {
      const result = String(reader.result || '');
      const base64Data = result.includes(',') ? result.split(',')[1] : result;
      try {
        showToast(`در حال ارسال ${file.name}...`);
        lockBottomWindow(1500);
        const msg = await invoke<ChatMessage>('send_bale_file', {
          chatId: targetChatId,
          fileName: file.name,
          mimeType: file.type || 'application/octet-stream',
          base64Data,
          caption,
        });
        setCurrentDraft('');
        setNewMsgIds((prev) => ({ ...prev, [msg.id]: true }));
        if (session?.prefs.sound_enabled) playSubtlePop();
        setDialogs((prev) =>
          prev.map((d) =>
            d.id === targetChatId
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

  const handleFileChosen = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (file) uploadLocalFile(file);
  };

  const handleReaction = async (messageId: string, emoji: string) => {
    if (!activeChat) return;
    try {
      const next = await invoke<ChatDialog[]>('toggle_reaction', {
        chatId: activeChat.id,
        messageId,
        emoji,
      });
      setDialogs(next);
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleDeleteMessage = async (msg: ChatMessage) => {
    if (!activeChat) return;
    try {
      const next = await invoke<ChatDialog[]>('delete_chat_message', {
        chatId: activeChat.id,
        messageId: msg.id,
      });
      setDialogs(next);
      showToast('پیام حذف شد');
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleToggleChatPin = async (dialog: ChatDialog) => {
    try {
      const next = await invoke<ChatDialog[]>('toggle_chat_pin', { chatId: dialog.id });
      setDialogs(next);
      showToast(dialog.pinned ? 'سنجاق گفتگو برداشته شد' : 'گفتگو در بالا سنجاق شد');
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleForwardTarget = async (targetChatId: string) => {
    if (!activeChat || !forwardMsg) return;
    try {
      const next = await invoke<ChatDialog[]>('forward_chat_message', {
        sourceChatId: activeChat.id,
        targetChatId,
        messageId: forwardMsg.id,
      });
      setDialogs(next);
      setForwardMsg(null);
      await selectChat(targetChatId);
      showToast('پیام هدایت شد');
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleRefresh = async () => {
    try {
      const list = await invoke<ChatDialog[]>('get_dialogs');
      setDialogs(list);
      if (activeChat && session?.mode === 'user') {
        const msgs = await invoke<ChatMessage[]>('get_chat_history', { chatId: activeChat.id });
        setDialogs((prev) => prev.map((x) => (x.id === activeChat.id ? { ...x, messages: msgs } : x)));
      }
      setPrivacy(await invoke<PrivacySnapshot>('get_privacy_snapshot'));
      showToast('گفتگوها همگام‌سازی شدند');
    } catch (e) {
      showToast(String(e));
    }
  };

  const handleLogout = async () => {
    try {
      await invoke('wipe_local_data');
      setSession(await invoke<StoredSession>('get_session_info'));
      setDialogs([]);
      setLocked(false);
      setShowPrivacy(false);
      setShowSettings(false);
      setShowNavDrawer(false);
    } catch (err) {
      showToast(String(err));
    }
  };

  const togglePrivacyBlur = async () => {
    if (!session) return;
    try {
      const nextPrefs = { ...session.prefs, privacy_blur: !session.prefs.privacy_blur };
      const updated = await invoke<StoredSession>('save_preferences', { prefs: nextPrefs });
      setSession(updated);
      applyPrefsToRoot(updated);
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleQuickLock = () => {
    if (session?.has_pin) {
      setLocked(true);
    } else {
      showToast('برای قفل فوری، ابتدا در تنظیمات → حریم خصوصی یک رمز عبور تنظیم کنید');
      if (session?.mode) setShowSettings(true);
    }
  };

  const handleStartCall = async (chatId: string, video: boolean) => {
    try {
      const payload = await invoke<CallSessionPayload>('start_bale_call', { chatId, video });
      setActiveCall(payload);
    } catch (err) {
      showToast(String(err));
      setShowCallsModal(true);
    }
  };

  const handleOpenExternalLink = (url: string) => {
    if (/^https?:\/\/meet\.bale\.ai(\/|$)/i.test(url.trim())) {
      void invoke('open_bale_meet_window', { meetUrl: url.trim() }).catch((err) => showToast(String(err)));
      return;
    }
    if (session?.prefs.guard_links ?? true) {
      setPendingUrl(url);
    } else {
      window.open(url, '_blank', 'noopener,noreferrer');
    }
  };

  const prefs = session?.prefs;
  const animClass = prefs && !prefs.animations_enabled ? 'no-anim' : '';
  const hoverClass = prefs && !prefs.show_hover_tools ? 'hide-hover-tools' : '';
  const blurClass = prefs?.privacy_blur ? 'privacy-veil' : '';

  if (!session || !session.mode) {
    return (
      <div className={`app-frame ${animClass}`}>
        <TitleBar
          title="بله دسکتاپ — Bale Client"
          blockedCount={privacy?.blocked_count}
          showStatus={prefs?.show_titlebar_status ?? true}
          privacyBlur={Boolean(prefs?.privacy_blur)}
          hasPin={Boolean(session?.has_pin)}
          onTogglePrivacyBlur={() => void togglePrivacyBlur()}
          onQuickLock={handleQuickLock}
        />
        <div className="app-viewport">
          <LoginView onAuthenticated={handleAuthenticated} />
        </div>
        {locked && (
          <LockScreen appName="بله" onUnlocked={() => setLocked(false)} onPanicWipe={() => void handleLogout()} />
        )}
        {toast && <div className="toast-banner">{toast}</div>}
      </div>
    );
  }

  const wallpaperClass = `wallpaper-${session.prefs.wallpaper || 'doodles'}`;
  const wallpaperStyle = computeWallpaperStyle(session.prefs, theme);
  const showInitialSkeleton = loadingChat && messages.length === 0;

  return (
    <div className={`app-frame ${animClass} ${hoverClass} ${blurClass}`}>
      <TitleBar
        title="بله دسکتاپ — Bale Client"
        blockedCount={privacy?.blocked_count}
        showStatus={session.prefs.show_titlebar_status ?? true}
        privacyBlur={Boolean(session.prefs.privacy_blur)}
        hasPin={Boolean(session.has_pin)}
        onTogglePrivacyBlur={() => void togglePrivacyBlur()}
        onQuickLock={handleQuickLock}
      />
      <div
        className={`tg-shell app-viewport ${session.prefs.compact_mode ? 'compact' : ''}`}
        onClick={() => setContextMenu(null)}
      >
      <aside className="tg-sidebar">
        <div className="tg-sidebar-head">
          <button className="icon-btn" onClick={() => setShowNavDrawer(true)} title="منو" aria-label="منو">
            <Menu size={20} />
          </button>

          <div className="tg-search-pill">
            <Search size={15} />
            <input
              ref={searchInputRef}
              placeholder="جستجو"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
            {search && (
              <button className="tg-clear-btn" onClick={() => setSearch('')} aria-label="پاک کردن">
                <X size={13} />
              </button>
            )}
          </div>

          <button
            className="icon-btn"
            onClick={() => setShowCallsModal(true)}
            title="تماس‌ها و ملاقات بله (Bale Meet)"
            aria-label="تماس‌ها و ملاقات بله"
          >
            <Video size={18} />
          </button>

          <button className="shield-chip" onClick={() => setShowPrivacy(true)} title="سپر حریم خصوصی">
            <ShieldCheck size={14} />
            <span>{privacy?.blocked_count ?? 0}</span>
          </button>
        </div>

        <div className="tg-folder-strip">
          {FOLDERS.map((f) => {
            const count = unreadByFolder[f.id] ?? 0;
            return (
              <button
                key={f.id}
                className={`tg-folder-tab ${folder === f.id ? 'active' : ''}`}
                onClick={() => setFolder(f.id)}
              >
                <span>{f.label}</span>
                {count > 0 && <span className="tg-folder-count">{count}</span>}
              </button>
            );
          })}
        </div>

        <div className="tg-dialog-list">
          {sortedFilteredDialogs.map((d) => {
            const chatDraft = drafts[d.id]?.trim();
            const isMuted = Boolean(mutedChats[d.id]);
            const lastMsg = d.messages[d.messages.length - 1];
            const isSaved = d.id === 'saved';

            return (
              <div
                key={d.id}
                className={`tg-dialog-row ${activeChat?.id === d.id ? 'active' : ''}`}
                onClick={() => void selectChat(d.id)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  setContextMenu({ kind: 'dialog', x: e.clientX, y: e.clientY, dialog: d, isMuted });
                }}
              >
                <PeerAvatar
                  dialog={d}
                  className="avatar-circle tg-dialog-avatar"
                  iconSize={20}
                  isSaved={isSaved}
                  showOnline
                />

                <div className="tg-dialog-body">
                  <div className="tg-dialog-top">
                    <span className="tg-dialog-name">
                      <span className="tg-dialog-name-text">{d.title}</span>
                      <PeerBadges dialog={d} iconSize={14} />
                      {isMuted && <BellOff size={12} className="tg-muted-icon" />}
                    </span>
                    <span className="tg-dialog-time-wrap">
                      {lastMsg?.outgoing &&
                        (lastMsg.status === 'sending' ? (
                          <Check size={13} className="tg-row-tick" />
                        ) : (
                          <CheckCheck size={13} className="tg-row-tick" />
                        ))}
                      <span className="tg-dialog-time">{d.last_time}</span>
                    </span>
                  </div>

                  <div className="tg-dialog-bottom">
                    <span className="tg-dialog-preview">
                      {chatDraft ? (
                        <>
                          <span className="tg-draft-label">پیش‌نویس: </span>
                          <span>{chatDraft}</span>
                        </>
                      ) : (
                        d.last_message || 'بدون پیام'
                      )}
                    </span>
                    <div className="tg-dialog-badges">
                      {d.pinned && <Pin size={12} className="tg-pin-glyph" />}
                      {d.unread > 0 && (
                        <span className={`tg-unread-pill ${isMuted ? 'muted' : ''}`}>{d.unread}</span>
                      )}
                    </div>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      </aside>

      <main
        className={`tg-stage ${wallpaperClass}`}
        style={wallpaperStyle}
        onDragOver={(e) => {
          if (activeChat && e.dataTransfer.types.includes('Files')) {
            e.preventDefault();
            setIsDragOver(true);
          }
        }}
        onDragLeave={() => setIsDragOver(false)}
        onDrop={(e) => {
          e.preventDefault();
          setIsDragOver(false);
          const f = e.dataTransfer.files?.[0];
          if (f && activeChat) uploadLocalFile(f);
        }}
      >
        {isDragOver && (
          <div className="tg-drop-overlay">
            <div className="tg-drop-card">
              <UploadCloud size={34} color="var(--tg-accent)" />
              <span>فایل را اینجا رها کنید تا ارسال شود</span>
            </div>
          </div>
        )}

        {activeChat ? (
          <>
            <header className="tg-chat-header">
              <div
                className="tg-chat-header-peer"
                onClick={() => setShowInfoPanel((v) => !v)}
                title="کلیک برای مشاهده اطلاعات گفتگو"
              >
                <PeerAvatar
                  dialog={activeChat}
                  className="avatar-circle"
                  size={40}
                  iconSize={18}
                  isSaved={activeChat.id === 'saved'}
                />
                <div style={{ minWidth: 0 }}>
                  <div className="tg-peer-title">
                    <span>{activeChat.title}</span>
                    <PeerBadges dialog={activeChat} iconSize={15} />
                  </div>
                  <div className="tg-peer-sub">
                    {activeChat.online ? <span className="tg-online-text">{activeChat.subtitle}</span> : activeChat.subtitle}
                    {' • '}
                    <span>{privacy?.ghost_mode ? 'حالت روح فعال' : 'عادی'}</span>
                  </div>
                </div>
              </div>

              <div className="tg-header-actions">
                <button
                  className="icon-btn"
                  onClick={() => void handleStartCall(activeChat.id, false)}
                  title="تماس صوتی"
                >
                  <Phone size={17} />
                </button>
                <button
                  className="icon-btn"
                  onClick={() => void handleStartCall(activeChat.id, true)}
                  title="تماس تصویری / ملاقات بله"
                >
                  <Video size={18} />
                </button>
                <button
                  className={`icon-btn ${chatSearchOpen ? 'is-on' : ''}`}
                  onClick={() => setChatSearchOpen((v) => !v)}
                  title="جستجو در این گفتگو (Ctrl+F)"
                >
                  <Search size={18} />
                </button>
                <button className="icon-btn" onClick={() => void handleRefresh()} title="همگام‌سازی پیام‌ها">
                  <RefreshCw size={17} className={loadingChat ? 'spin' : ''} />
                </button>
                <button
                  className={`icon-btn ${showInfoPanel ? 'is-on' : ''}`}
                  onClick={() => setShowInfoPanel((v) => !v)}
                  title="اطلاعات گفتگو و فایل‌ها"
                >
                  <PanelRight size={18} />
                </button>
              </div>
            </header>

            {pinnedMessage && (
              <div className="tg-pinned-bar" onClick={() => jumpToMessage(pinnedMessage.id)}>
                <div className="tg-pinned-stripe" />
                <div className="tg-pinned-content">
                  <div className="tg-pinned-label">پیام سنجاق‌شده</div>
                  <div className="tg-pinned-text">
                    {pinnedMessage.text || pinnedMessage.media?.file_name || 'پیام رسانه‌ای'}
                  </div>
                </div>
                <button
                  className="icon-btn"
                  style={{ width: 28, height: 28 }}
                  onClick={(e) => {
                    e.stopPropagation();
                    setPinnedMsgByChat((prev) => ({ ...prev, [activeChat.id]: '__NONE__' }));
                  }}
                  title="برداشتن سنجاق"
                >
                  <X size={14} />
                </button>
              </div>
            )}

            {chatSearchOpen && (
              <div className="tg-inchat-search">
                <Search size={15} color="var(--text-muted)" />
                <input
                  ref={chatSearchInputRef}
                  placeholder="جستجو در پیام‌های این گفتگو..."
                  value={chatSearchQuery}
                  onChange={(e) => setChatSearchQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && searchMatches.length > 0) {
                      e.preventDefault();
                      const nextIdx = (searchHitIndex - 1 + searchMatches.length) % searchMatches.length;
                      setSearchHitIndex(nextIdx);
                      jumpToMessage(searchMatches[nextIdx]);
                    }
                  }}
                  autoFocus
                />
                {chatSearchQuery && (
                  <span style={{ fontSize: '0.74rem', color: 'var(--text-secondary)', whiteSpace: 'nowrap' }}>
                    {searchMatches.length > 0 ? `${searchHitIndex + 1} از ${searchMatches.length}` : '۰ مورد'}
                  </span>
                )}
                {searchMatches.length > 1 && (
                  <>
                    <button
                      className="icon-btn"
                      style={{ width: 28, height: 28 }}
                      onClick={() => {
                        const nextIdx = (searchHitIndex - 1 + searchMatches.length) % searchMatches.length;
                        setSearchHitIndex(nextIdx);
                        jumpToMessage(searchMatches[nextIdx]);
                      }}
                      title="مورد قبلی"
                    >
                      <ChevronUp size={15} />
                    </button>
                    <button
                      className="icon-btn"
                      style={{ width: 28, height: 28 }}
                      onClick={() => {
                        const nextIdx = (searchHitIndex + 1) % searchMatches.length;
                        setSearchHitIndex(nextIdx);
                        jumpToMessage(searchMatches[nextIdx]);
                      }}
                      title="مورد بعدی"
                    >
                      <ChevronDown size={15} />
                    </button>
                  </>
                )}
                <button
                  className="icon-btn"
                  style={{ width: 28, height: 28 }}
                  onClick={() => {
                    setChatSearchOpen(false);
                    setChatSearchQuery('');
                  }}
                >
                  <X size={15} />
                </button>
              </div>
            )}

            {/* Message History Canvas */}
            <div
              ref={scrollBoxRef}
              className="tg-messages-scroll"
              onScroll={(e) => {
                const el = e.currentTarget;
                const distFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
                const atBottom = distFromBottom < 48;
                isAtBottomRef.current = atBottom;
                setShowScrollBottom(distFromBottom > 180);
                if (atBottom) setUnreadWhileUp(0);
                if (
                  el.scrollTop < 70 &&
                  session.mode === 'user' &&
                  messages.length >= 20 &&
                  hasMoreByChat[activeChat.id] !== false &&
                  !loadingMoreRef.current
                ) {
                  void handleLoadMore();
                }
              }}
            >
              <div ref={messagesColRef} className="tg-messages-col">
                <div className="tg-messages-spacer" />

                {showInitialSkeleton ? (
                  <div className="skeleton-stack">
                    <div className="skeleton-bubble" style={{ width: '48%' }} />
                    <div className="skeleton-bubble out" style={{ width: '38%' }} />
                    <div className="skeleton-bubble" style={{ width: '60%' }} />
                  </div>
                ) : (
                  <>
                    {messages.length > 0 && session.mode === 'user' && (
                      loadingMore ? (
                        <div className="tg-date-pill">در حال بارگذاری پیام‌های قدیمی‌تر...</div>
                      ) : hasMoreByChat[activeChat.id] === false ? (
                        <div className="tg-date-pill">ابتدای تاریخچه گفتگو</div>
                      ) : (
                        <button type="button" className="tg-load-more-pill" onClick={() => void handleLoadMore()}>
                          بارگذاری پیام‌های قدیمی‌تر
                        </button>
                      )
                    )}
                    {messages.length > 0 && session.mode !== 'user' && (
                      <div className="tg-date-pill">تاریخچه گفتگو</div>
                    )}
                    {messages.map((m, idx) => {
                      const prev = idx > 0 ? messages[idx - 1] : null;
                      const next = idx < messages.length - 1 ? messages[idx + 1] : null;
                      const isFirstInGroup = !prev || prev.outgoing !== m.outgoing || prev.sender !== m.sender;
                      const isLastInGroup = !next || next.outgoing !== m.outgoing || next.sender !== m.sender;
                      const isForwarded = m.text.startsWith('↪ هدایت‌شده از ');
                      const [fwdHead, ...fwdBody] = isForwarded ? m.text.split('\n') : ['', m.text];
                      const displayBody = isForwarded ? fwdBody.join('\n') : m.text;
                      const isPlaying = playingVoiceId === m.id;
                      const isPinnedThis = pinnedMessage?.id === m.id;
                      const isNewMsg = Boolean(newMsgIds[m.id]);

                      return (
                        <div
                          id={`msg-${m.id}`}
                          key={m.id}
                          className={`tg-msg-row ${m.outgoing ? 'outgoing' : 'incoming'} ${
                            isFirstInGroup ? 'group-start' : 'group-mid'
                          } ${isLastInGroup ? 'group-end' : ''} ${isNewMsg ? 'is-new' : ''} ${
                            flashedMsgId === m.id ? 'tg-flash' : ''
                          }`}
                          onDoubleClick={() => {
                            setEditingMsg(null);
                            setReplyToMsg(m);
                            composerRef.current?.focus();
                          }}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            setContextMenu({
                              kind: 'message',
                              x: e.clientX,
                              y: e.clientY,
                              message: m,
                              isPinned: isPinnedThis,
                            });
                          }}
                        >
                          <div className={`tg-bubble ${isLastInGroup ? 'with-tail' : ''}`}>
                            {!m.outgoing && isFirstInGroup && activeChat.category !== 'private' && (
                              <div className="tg-msg-sender">{m.sender}</div>
                            )}

                            {isForwarded && <div className="tg-fwd-header">{fwdHead}</div>}

                            {m.reply_to && (
                              <div
                                className="tg-reply-quote"
                                onClick={() => {
                                  const match = messages.find(
                                    (cand) => cand.id !== m.id && cand.text && m.reply_to?.includes(cand.text.slice(0, 18))
                                  );
                                  if (match) jumpToMessage(match.id);
                                }}
                              >
                                {m.reply_to}
                              </div>
                            )}

                            {m.media && (
                              <MediaBubble
                                media={m.media}
                                autoLoad={session.prefs.auto_load_media}
                                onOpenLightbox={(src, name) => setLightbox({ src, name })}
                                onToast={showToast}
                              />
                            )}

                            {m.is_voice && !m.media && (
                              <div className={`voice-bar ${isPlaying ? 'playing' : ''}`}>
                                <button
                                  type="button"
                                  className="voice-play-btn"
                                  onClick={() => {
                                    if (isPlaying) {
                                      setPlayingVoiceId(null);
                                    } else {
                                      setPlayingVoiceId(m.id);
                                      setTimeout(() => setPlayingVoiceId((cur) => (cur === m.id ? null : cur)), 3800);
                                    }
                                  }}
                                >
                                  {isPlaying ? <Pause size={14} fill="#fff" /> : <Play size={14} fill="#fff" />}
                                </button>
                                <div className="voice-waves">
                                  {[9, 17, 11, 21, 15, 10, 19, 23, 14, 18, 11, 16, 12, 19].map((h, i) => (
                                    <span key={i} className={isPlaying ? 'wave-active' : ''} style={{ height: h }} />
                                  ))}
                                </div>
                                <span style={{ fontSize: '0.72rem', color: 'var(--text-secondary)', fontVariantNumeric: 'tabular-nums' }}>
                                  {m.voice_duration || '0:15'}
                                </span>
                              </div>
                            )}

                            {displayBody && (
                              <div className="tg-msg-text">
                                {renderRichMessageText(displayBody, chatSearchQuery, handleOpenExternalLink)}
                              </div>
                            )}

                            <div className="tg-msg-meta">
                              {m.reactions.length > 0 && (
                                <div className="tg-reactions-row">
                                  {m.reactions.map((r) => (
                                    <button
                                      key={r.emoji}
                                      className={`tg-reaction-pill ${r.me ? 'me' : ''}`}
                                      onClick={() => void handleReaction(m.id, r.emoji)}
                                    >
                                      <span>{r.emoji}</span>
                                      <span>{r.count}</span>
                                    </button>
                                  ))}
                                </div>
                              )}

                              <span className="tg-msg-time">
                                {editedIds[m.id] && <span className="tg-edited-tag">ویرایش‌شده</span>}
                                <span>{m.time}</span>
                                {m.outgoing &&
                                  (m.status === 'sending' ? (
                                    <Check size={14} className="tg-status-pending" />
                                  ) : (
                                    <CheckCheck size={14} className="tg-status-tick" />
                                  ))}
                              </span>
                            </div>

                            {isLastInGroup && (
                              <svg className="tg-bubble-tail" viewBox="0 0 11 20" width="11" height="20" aria-hidden="true">
                                <path d="M0 0C0 10.5 4.2 16.5 11 20H0V0Z" fill="currentColor" />
                              </svg>
                            )}
                          </div>

                          <div className="tg-hover-tools">
                            <button
                              className="tg-hover-btn"
                              onClick={() => {
                                setEditingMsg(null);
                                setReplyToMsg(m);
                                composerRef.current?.focus();
                              }}
                              title="پاسخ"
                            >
                              <Reply size={13} />
                            </button>
                            <button className="tg-hover-btn" onClick={() => setForwardMsg(m)} title="هدایت">
                              <Forward size={13} />
                            </button>
                            <button
                              className="tg-hover-btn"
                              onClick={(e) => {
                                e.stopPropagation();
                                const r = e.currentTarget.getBoundingClientRect();
                                setContextMenu({
                                  kind: 'message',
                                  x: r.left,
                                  y: r.bottom + 4,
                                  message: m,
                                  isPinned: isPinnedThis,
                                });
                              }}
                              title="گزینه‌های بیشتر"
                            >
                              <MoreVertical size={13} />
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </>
                )}
              </div>
            </div>

            {showScrollBottom && (
              <button
                className="tg-scroll-bottom"
                onClick={() => {
                  isAtBottomRef.current = true;
                  setShowScrollBottom(false);
                  setUnreadWhileUp(0);
                  snapToBottom(true);
                }}
                title="پرش به آخرین پیام"
              >
                <ArrowDown size={19} />
                {unreadWhileUp > 0 && <span className="tg-scroll-badge">{unreadWhileUp}</span>}
              </button>
            )}

            <div className="tg-composer-dock">
              <div className="tg-composer-shell">
                {showEmojis && (
                  <div className="tg-emoji-drawer" onClick={(e) => e.stopPropagation()}>
                    {EMOJI_GROUPS.map((grp) => (
                      <div key={grp.label} style={{ marginBottom: 8 }}>
                        <div className="tg-emoji-title">{grp.label}</div>
                        <div className="tg-emoji-grid">
                          {grp.emojis.map((em) => (
                            <button
                              key={em}
                              type="button"
                              className="emoji-btn"
                              onClick={() => {
                                setCurrentDraft(draft + em);
                                composerRef.current?.focus();
                              }}
                            >
                              {em}
                            </button>
                          ))}
                        </div>
                      </div>
                    ))}
                  </div>
                )}

                {(replyToMsg || editingMsg) && (
                  <div className="tg-composer-banner">
                    <div className="tg-composer-banner-bar" />
                    {editingMsg ? <Pencil size={15} color="var(--tg-accent)" /> : <Reply size={15} color="var(--tg-accent)" />}
                    <div className="tg-composer-banner-copy">
                      <div className="tg-composer-banner-title">
                        {editingMsg ? 'ویرایش پیام' : `پاسخ به ${replyToMsg?.sender}`}
                      </div>
                      <div className="tg-composer-banner-text">
                        {editingMsg ? editingMsg.text : replyToMsg?.text || replyToMsg?.media?.file_name || 'پیام رسانه‌ای'}
                      </div>
                    </div>
                    <button
                      type="button"
                      className="icon-btn"
                      style={{ width: 28, height: 28 }}
                      onClick={() => {
                        setReplyToMsg(null);
                        setEditingMsg(null);
                      }}
                    >
                      <X size={15} />
                    </button>
                  </div>
                )}

                {isRecording ? (
                  <div className="tg-recording-row">
                    <button
                      type="button"
                      className="icon-btn"
                      style={{ color: '#e53935' }}
                      onClick={() => setIsRecording(false)}
                      title="لغو ضبط"
                    >
                      <Trash2 size={18} />
                    </button>
                    <div className="tg-recording-status">
                      <span className="tg-rec-dot" />
                      <span className="tg-rec-timer">
                        {Math.floor(recordSecs / 60)}:{String(recordSecs % 60).padStart(2, '0')}
                      </span>
                      <span style={{ color: 'var(--text-secondary)', fontSize: '0.8rem' }}>
                        در حال ضبط پیام صوتی...
                      </span>
                    </div>
                    <button
                      type="button"
                      className="tg-action-fab send-mode"
                      onClick={() => void handleSendVoiceNote()}
                      title="ارسال پیام صوتی"
                    >
                      <Send size={18} />
                    </button>
                  </div>
                ) : (
                  <div className="tg-composer-row">
                    <input type="file" ref={fileInputRef} style={{ display: 'none' }} onChange={handleFileChosen} />
                    <button type="button" className="icon-btn" onClick={() => setShowEmojis((v) => !v)} title="شکلک‌ها">
                      <Smile size={20} />
                    </button>

                    <textarea
                      ref={composerRef}
                      rows={1}
                      className="tg-composer-textarea"
                      placeholder="پیام..."
                      value={draft}
                      onChange={(e) => setCurrentDraft(e.target.value)}
                      onPaste={(e) => {
                        const file = e.clipboardData?.files?.[0];
                        if (file) {
                          e.preventDefault();
                          uploadLocalFile(file);
                        }
                      }}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' && session.prefs.send_on_enter && !e.shiftKey) {
                          e.preventDefault();
                          void submitMessage();
                        } else if (e.key === 'ArrowUp' && !draft.trim() && activeChat) {
                          const lastOwn = [...activeChat.messages].reverse().find((m) => m.outgoing && m.text);
                          if (lastOwn) {
                            e.preventDefault();
                            setReplyToMsg(null);
                            setEditingMsg(lastOwn);
                            setCurrentDraft(lastOwn.text);
                          }
                        }
                      }}
                    />

                    <button
                      type="button"
                      className="icon-btn"
                      onClick={() => fileInputRef.current?.click()}
                      title="پیوست فایل یا تصویر"
                    >
                      <Paperclip size={19} />
                    </button>

                    {draft.trim() || editingMsg ? (
                      <button
                        type="button"
                        className="tg-action-fab send-mode"
                        onClick={() => void submitMessage()}
                        aria-label="ارسال"
                      >
                        {editingMsg ? <Check size={19} /> : <Send size={18} />}
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="tg-action-fab mic-mode"
                        onClick={() => setIsRecording(true)}
                        title="ضبط پیام صوتی"
                      >
                        <Mic size={19} />
                      </button>
                    )}
                  </div>
                )}
              </div>
            </div>
          </>
        ) : (
          <div className="tg-empty-stage">
            <div className="tg-empty-pill">یک گفتگو را برای شروع انتخاب کنید</div>
          </div>
        )}
      </main>

      {activeChat && (
        <ChatInfoPanel
          chat={activeChat}
          open={showInfoPanel}
          muted={Boolean(mutedChats[activeChat.id])}
          privacy={privacy}
          onClose={() => setShowInfoPanel(false)}
          onToggleMute={() => {
            setMutedChats((prev) => ({ ...prev, [activeChat.id]: !prev[activeChat.id] }));
            showToast(mutedChats[activeChat.id] ? 'اعلان‌ها فعال شد' : 'گفتگو بی‌صدا شد');
          }}
          onTogglePinChat={() => void handleToggleChatPin(activeChat)}
          onOpenSearch={() => setChatSearchOpen(true)}
          onOpenPrivacy={() => setShowPrivacy(true)}
          onJumpToMessage={(msgId) => jumpToMessage(msgId)}
        />
      )}

      <NavDrawer
        open={showNavDrawer}
        session={session}
        privacy={privacy}
        theme={theme}
        onClose={() => setShowNavDrawer(false)}
        onToggleTheme={() => void toggleTheme()}
        onOpenSaved={openSavedMessages}
        onFocusChats={() => {
          setFolder('all');
          searchInputRef.current?.focus();
        }}
        onOpenCalls={() => setShowCallsModal(true)}
        onOpenSettings={() => setShowSettings(true)}
        onOpenPrivacy={() => setShowPrivacy(true)}
        onServiceToast={showToast}
        onLogout={() => void handleLogout()}
      />

      <ContextMenu
        menu={contextMenu}
        quickReactions={QUICK_REACTIONS}
        onClose={() => setContextMenu(null)}
        onReact={(msgId, emoji) => void handleReaction(msgId, emoji)}
        onReply={(msg) => {
          setEditingMsg(null);
          setReplyToMsg(msg);
          composerRef.current?.focus();
        }}
        onEdit={(msg) => {
          setReplyToMsg(null);
          setEditingMsg(msg);
          setCurrentDraft(msg.text);
          composerRef.current?.focus();
        }}
        onCopy={(msg) => {
          void navigator.clipboard.writeText(msg.text);
          showToast('متن پیام کپی شد');
        }}
        onPinMessage={(msg) => {
          if (!activeChat) return;
          const isSame = pinnedMessage?.id === msg.id;
          setPinnedMsgByChat((prev) => ({ ...prev, [activeChat.id]: isSame ? '__NONE__' : msg.id }));
          showToast(isSame ? 'سنجاق پیام برداشته شد' : 'پیام سنجاق شد');
        }}
        onForward={(msg) => setForwardMsg(msg)}
        onDelete={(msg) => void handleDeleteMessage(msg)}
        onToggleChatPin={(d) => void handleToggleChatPin(d)}
        onToggleChatMute={(d) => {
          setMutedChats((prev) => ({ ...prev, [d.id]: !prev[d.id] }));
          showToast(mutedChats[d.id] ? 'اعلان گفتگو فعال شد' : 'گفتگو بی‌صدا شد');
        }}
        onMarkChatRead={(d) => {
          setDialogs((prev) =>
            prev.map((x) => (x.id === d.id ? { ...x, unread: x.unread > 0 ? 0 : 1 } : x))
          );
        }}
        onOpenDialogInfo={(d) => {
          void selectChat(d.id);
          setShowInfoPanel(true);
        }}
      />

      {forwardMsg && (
        <ForwardModal
          message={forwardMsg}
          dialogs={dialogs}
          onClose={() => setForwardMsg(null)}
          onSelectTarget={(targetId) => void handleForwardTarget(targetId)}
        />
      )}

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
          onLockNow={() => setLocked(true)}
          onToast={showToast}
          onLogout={handleLogout}
        />
      )}

      {pendingUrl && (
        <LinkGuardModal rawUrl={pendingUrl} onClose={() => setPendingUrl(null)} onToast={showToast} />
      )}

      {showCallsModal && (
        <BaleCallsModal
          activeChat={activeChat}
          onClose={() => setShowCallsModal(false)}
          onJoinCallSession={(s) => setActiveCall(s)}
          onStartChatCall={(cid, video) => void handleStartCall(cid, video)}
          onToast={showToast}
        />
      )}

      {activeCall && (
        <BaleCallOverlay
          callSession={activeCall}
          onEnded={() => setActiveCall(null)}
          onToast={showToast}
        />
      )}

      {locked && (
        <LockScreen appName="بله" onUnlocked={() => setLocked(false)} onPanicWipe={() => void handleLogout()} />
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
    </div>
  );
}

export default App;
