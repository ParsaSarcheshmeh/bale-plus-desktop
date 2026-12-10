import { invoke } from '@tauri-apps/api/core';
import { isBrowserSupported } from 'livekit-client';
import {
  CheckCircle2,
  Copy,
  ExternalLink,
  Link2,
  Phone,
  PhoneCall,
  PlusCircle,
  RefreshCw,
  ShieldAlert,
  Users,
  Video,
  X,
} from 'lucide-react';
import { useEffect, useState } from 'react';
import type { CallLogSummary, CallSessionPayload, ChatDialog } from '../types';

interface Props {
  activeChat: ChatDialog | null;
  onClose: () => void;
  onJoinCallSession: (session: CallSessionPayload) => void;
  onStartChatCall: (chatId: string, video: boolean) => void;
  onToast: (msg: string) => void;
}

function formatDuration(secs: number): string {
  if (!secs || secs <= 0) return '—';
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  return `${m}:${String(s).padStart(2, '0')}`;
}

export function BaleCallsModal({
  activeChat,
  onClose,
  onJoinCallSession,
  onStartChatCall,
  onToast,
}: Props) {
  const [ongoing, setOngoing] = useState<CallSessionPayload[]>([]);
  const [logs, setLogs] = useState<CallLogSummary[]>([]);
  const [loading, setLoading] = useState(false);
  const [creatingLink, setCreatingLink] = useState(false);
  const [joiningLink, setJoiningLink] = useState(false);
  const [generated, setGenerated] = useState<CallSessionPayload | null>(null);
  const [joinInput, setJoinInput] = useState('');

  const webRtcReady = typeof RTCPeerConnection !== 'undefined' && isBrowserSupported();

  const loadData = async () => {
    setLoading(true);
    try {
      const [og, cl] = await Promise.all([
        invoke<CallSessionPayload[]>('get_bale_ongoing_calls').catch(() => []),
        invoke<CallLogSummary[]>('get_bale_call_logs').catch(() => []),
      ]);
      setOngoing(og);
      setLogs(cl);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadData();
  }, []);

  const handleOpenMeetWindow = async (url: string) => {
    try {
      await invoke('open_bale_meet_window', { meetUrl: url || 'https://meet.bale.ai' });
      onToast('پنجره امن meet.bale.ai با WebRTC باز شد');
    } catch (err) {
      onToast(String(err));
    }
  };

  const handleGenerateLink = async () => {
    setCreatingLink(true);
    try {
      const res = await invoke<CallSessionPayload>('generate_bale_meet_link', { callId: null });
      const resolvedLink =
        res.link || (res.room ? `https://meet.bale.ai/${res.room}` : 'https://meet.bale.ai');
      const normalized: CallSessionPayload = {
        ...res,
        link: resolvedLink,
        video: true,
        is_group: true,
        title: res.title || 'جلسه بومی Bale Meet',
      };
      setGenerated(normalized);
      try {
        await navigator.clipboard?.writeText(resolvedLink);
        onToast('لینک جلسه Bale Meet ساخته و کپی شد');
      } catch {
        onToast('لینک جلسه Bale Meet ساخته شد');
      }
    } catch (err) {
      onToast(String(err));
    } finally {
      setCreatingLink(false);
    }
  };

  const handleJoinByInput = async (e: React.FormEvent) => {
    e.preventDefault();
    const raw = joinInput.trim();
    if (!raw) return;
    setJoiningLink(true);
    try {
      const res = await invoke<CallSessionPayload>('join_bale_meet_link', { linkOrSlug: raw });
      if (res.url && res.token) {
        onJoinCallSession({
          ...res,
          video: true,
          is_group: true,
          link: res.link || (raw.startsWith('http') ? raw : `https://meet.bale.ai/${raw}`),
        });
        onClose();
      } else {
        await handleOpenMeetWindow(
          res.link || (raw.startsWith('http') ? raw : `https://meet.bale.ai/${raw}`),
        );
      }
    } catch {
      await handleOpenMeetWindow(raw.startsWith('http') ? raw : `https://meet.bale.ai/${raw}`);
    } finally {
      setJoiningLink(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="call-hub-modal" onClick={(e) => e.stopPropagation()}>
        <div className="call-hub-head">
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <div className="call-hub-icon">
              <Video size={18} />
            </div>
            <div>
              <div style={{ fontWeight: 800, fontSize: '0.96rem' }}>
                تماس‌ها و ملاقات بله (meet.bale.ai)
              </div>
              <div style={{ fontSize: '0.73rem', color: 'var(--text-secondary)' }}>
                اتصال بومی LiveKit درون‌برنامه و اتاق‌های ویدیویی امن
              </div>
            </div>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
            <span className={`call-webrtc-badge ${webRtcReady ? 'ok' : 'warn'}`}>
              {webRtcReady ? <CheckCircle2 size={13} /> : <ShieldAlert size={13} />}
              {webRtcReady ? 'WebRTC آماده' : 'WebRTC محدود'}
            </span>
            <button className="icon-btn" onClick={() => void loadData()} title="به‌روزرسانی">
              <RefreshCw size={16} className={loading ? 'spin' : ''} />
            </button>
            <button className="icon-btn" onClick={onClose} title="بستن">
              <X size={18} />
            </button>
          </div>
        </div>

        <div className="call-hub-body">
          <div className="call-meet-hero">
            <div
              style={{
                display: 'flex',
                justifyContent: 'space-between',
                alignItems: 'center',
                gap: 10,
                flexWrap: 'wrap',
              }}
            >
              <div>
                <div style={{ fontWeight: 800, fontSize: '0.9rem' }}>
                  ملاقات تصویری بله (Bale Meet)
                </div>
                <div style={{ fontSize: '0.75rem', color: 'var(--text-secondary)', marginTop: 2 }}>
                  ساخت لینک مستقیم اتاق یا پیوستن بومی به جلسات meet.bale.ai
                </div>
              </div>
              <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                <button
                  className="wp-seed-btn"
                  onClick={() => void handleGenerateLink()}
                  disabled={creatingLink}
                >
                  <PlusCircle size={15} />
                  <span>{creatingLink ? 'در حال ساخت...' : 'ساخت لینک جلسه'}</span>
                </button>
                <button
                  className="call-mini-btn"
                  onClick={() => void handleOpenMeetWindow('https://meet.bale.ai')}
                >
                  <ExternalLink size={14} />
                  <span>باز کردن meet.bale.ai</span>
                </button>
              </div>
            </div>

            {generated && (
              <div className="call-generated-box">
                <div
                  dir="ltr"
                  style={{
                    fontSize: '0.78rem',
                    fontWeight: 700,
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                  }}
                >
                  {generated.link}
                </div>
                <div style={{ display: 'flex', gap: 6 }}>
                  <button
                    className="call-mini-btn"
                    onClick={() => {
                      void navigator.clipboard?.writeText(generated.link);
                      onToast('لینک کپی شد');
                    }}
                  >
                    <Copy size={13} />
                    <span>کپی</span>
                  </button>
                  {generated.token && generated.url ? (
                    <button
                      className="call-mini-btn primary"
                      onClick={() => {
                        onJoinCallSession(generated);
                        onClose();
                      }}
                    >
                      <Video size={13} />
                      <span>ورود بومی</span>
                    </button>
                  ) : (
                    <button
                      className="call-mini-btn primary"
                      onClick={() => void handleOpenMeetWindow(generated.link)}
                    >
                      <ExternalLink size={13} />
                      <span>ورود در Meet</span>
                    </button>
                  )}
                </div>
              </div>
            )}

            <form className="call-join-form" onSubmit={(e) => void handleJoinByInput(e)}>
              <Link2 size={16} style={{ opacity: 0.7, flexShrink: 0 }} />
              <input
                dir="ltr"
                value={joinInput}
                onChange={(e) => setJoinInput(e.target.value)}
                placeholder="https://meet.bale.ai/xxxx یا شناسه جلسه را وارد کنید..."
              />
              <button
                type="submit"
                className="call-mini-btn primary"
                disabled={joiningLink || !joinInput.trim()}
              >
                {joiningLink ? 'در حال اتصال...' : 'پیوستن'}
              </button>
            </form>
          </div>

          {activeChat && (
            <div className="call-section">
              <div className="call-section-title">شروع تماس با گفتگوی فعلی ({activeChat.title})</div>
              <div style={{ display: 'flex', gap: 8 }}>
                <button
                  className="call-mini-btn"
                  style={{ flex: 1, justifyContent: 'center', padding: '9px 12px' }}
                  onClick={() => {
                    onClose();
                    onStartChatCall(activeChat.id, false);
                  }}
                >
                  <Phone size={15} />
                  <span>تماس صوتی</span>
                </button>
                <button
                  className="call-mini-btn primary"
                  style={{ flex: 1, justifyContent: 'center', padding: '9px 12px' }}
                  onClick={() => {
                    onClose();
                    onStartChatCall(activeChat.id, true);
                  }}
                >
                  <Video size={15} />
                  <span>تماس تصویری / Meet</span>
                </button>
              </div>
            </div>
          )}

          {ongoing.length > 0 && (
            <div className="call-section">
              <div className="call-section-title">تماس‌های در حال برگزاری</div>
              <div className="call-list">
                {ongoing.map((item) => (
                  <div key={item.call_id} className="call-row">
                    <div className="call-row-badge live">
                      <Users size={15} />
                    </div>
                    <div className="call-row-meta">
                      <div className="call-row-title">{item.title || 'جلسه فعال بله'}</div>
                      <div className="call-row-sub">
                        {item.is_group ? 'جلسه گروهی / Bale Meet' : 'تماس فعال'}
                      </div>
                    </div>
                    <button
                      className="call-mini-btn primary"
                      onClick={() => {
                        onJoinCallSession(item);
                        onClose();
                      }}
                    >
                      پیوستن بومی
                    </button>
                  </div>
                ))}
              </div>
            </div>
          )}

          <div className="call-section">
            <div className="call-section-title">تاریخچه تماس‌ها و جلسات اخیر</div>
            {logs.length === 0 ? (
              <div className="call-empty">
                {loading
                  ? 'در حال دریافت تاریخچه تماس‌ها...'
                  : 'تاریخچه تماس فعالی یافت نشد یا در حالت پیش‌نمایش هستید.'}
              </div>
            ) : (
              <div className="call-list">
                {logs.map((item) => (
                  <div key={`${item.call_id}-${item.time}`} className="call-row">
                    <div className="call-row-badge">
                      <PhoneCall size={15} />
                    </div>
                    <div className="call-row-meta">
                      <div className="call-row-title">{item.title}</div>
                      <div className="call-row-sub">
                        {item.time} • {formatDuration(item.duration)}
                      </div>
                    </div>
                    {item.link && (
                      <button
                        className="call-mini-btn"
                        onClick={() => void handleOpenMeetWindow(item.link)}
                      >
                        <ExternalLink size={13} />
                        <span>لینک</span>
                      </button>
                    )}
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
