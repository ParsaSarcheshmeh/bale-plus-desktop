import { invoke } from '@tauri-apps/api/core';
import { isBrowserSupported } from 'livekit-client';
import {
  CheckCircle2,
  Copy,
  ExternalLink,
  Link2,
  Phone,
  PhoneCall,
  Plus,
  RefreshCw,
  ShieldAlert,
  Video,
  X,
} from 'lucide-react';
import { useEffect, useState } from 'react';
import { CallLogSummary, CallSessionPayload, ChatDialog } from '../types';

interface Props {
  activeChat: ChatDialog | null;
  onClose: () => void;
  onJoinCallSession: (session: CallSessionPayload) => void;
  onStartChatCall: (chatId: string, video: boolean) => void;
  onToast: (msg: string) => void;
}

export function BaleCallsModal({
  activeChat,
  onClose,
  onJoinCallSession,
  onStartChatCall,
  onToast,
}: Props) {
  const [linkInput, setLinkInput] = useState('');
  const [createdLink, setCreatedLink] = useState<string | null>(null);
  const [ongoing, setOngoing] = useState<CallSessionPayload[]>([]);
  const [logs, setLogs] = useState<CallLogSummary[]>([]);
  const [busy, setBusy] = useState(false);

  const webRtcReady = typeof RTCPeerConnection !== 'undefined' && isBrowserSupported();

  const refresh = async () => {
    setBusy(true);
    try {
      const [act, hist] = await Promise.all([
        invoke<CallSessionPayload[]>('get_bale_ongoing_calls').catch(() => []),
        invoke<CallLogSummary[]>('get_bale_call_logs').catch(() => []),
      ]);
      setOngoing(act);
      setLogs(hist);
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    void refresh();
  }, []);

  const handleGenerateMeetLink = async () => {
    setBusy(true);
    try {
      const res = await invoke<CallSessionPayload>('generate_bale_meet_link', { callId: null });
      const finalLink = res.link || (res.room ? `https://meet.bale.ai/${res.room}` : 'https://meet.bale.ai');
      setCreatedLink(finalLink);
      try {
        await navigator.clipboard.writeText(finalLink);
        onToast('لینک جلسه Bale Meet ساخته و کپی شد');
      } catch {
        onToast('لینک جلسه Bale Meet ساخته شد');
      }
      if (res.token && res.url) {
        onJoinCallSession({
          ...res,
          link: finalLink,
          video: true,
          is_group: true,
          title: res.title || 'جلسه بومی Bale Meet',
        });
        onClose();
      }
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleJoinLink = async (e: React.FormEvent) => {
    e.preventDefault();
    const raw = linkInput.trim();
    if (!raw) return;
    setBusy(true);
    try {
      const session = await invoke<CallSessionPayload>('join_bale_meet_link', {
        linkOrSlug: raw,
      });
      if (session.token && session.url) {
        onJoinCallSession({
          ...session,
          video: true,
          is_group: true,
          link: session.link || raw,
        });
        onClose();
      } else {
        await invoke('open_bale_meet_window', { meetUrl: session.link || raw });
        onToast('جلسه در پنجره بومی meet.bale.ai باز شد');
      }
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card modal-wide" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <PhoneCall size={20} color="var(--bale-primary)" />
            <h3 style={{ margin: 0 }}>تماس‌ها و ملاقات بله (Bale Meet)</h3>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <span
              className={`call-webrtc-badge ${webRtcReady ? 'ok' : 'warn'}`}
              title="وضعیت موتور LiveKit WebRTC درون‌برنامه‌ای"
            >
              {webRtcReady ? <CheckCircle2 size={13} /> : <ShieldAlert size={13} />}
              {webRtcReady ? 'WebRTC و LiveKit آماده' : 'WebRTC محدود'}
            </span>
            <button className="icon-btn" onClick={() => void refresh()} title="بروزرسانی">
              <RefreshCw size={17} className={busy ? 'spin-icon' : ''} />
            </button>
            <button className="icon-btn" onClick={onClose}>
              <X size={18} />
            </button>
          </div>
        </div>

        <div className="modal-body" style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
          <div className="call-meet-hero">
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
              <div>
                <div style={{ fontWeight: 700, fontSize: '0.96rem' }}>ملاقات تصویری بومی (meet.bale.ai)</div>
                <div style={{ fontSize: '0.78rem', opacity: 0.78, marginTop: 2 }}>
                  اتصال مستقیم به اتاق‌های LiveKit درون برنامه با پشتیبانی WebRTC، اشتراک صفحه و تغییر میکروفون
                </div>
              </div>
              <div style={{ display: 'flex', gap: 8, flexShrink: 0 }}>
                <button
                  className="btn-primary-pill"
                  disabled={busy}
                  onClick={() => void handleGenerateMeetLink()}
                >
                  <Plus size={15} /> ساخت و ورود بومی
                </button>
                <button
                  className="btn-secondary-pill"
                  onClick={() =>
                    void invoke('open_bale_meet_window', {
                      meetUrl: createdLink || linkInput || 'https://meet.bale.ai',
                    }).catch((e) => onToast(String(e)))
                  }
                >
                  <ExternalLink size={15} /> پنجره meet.bale.ai
                </button>
              </div>
            </div>

            {createdLink && (
              <div className="meet-link-pill">
                <span style={{ direction: 'ltr', overflow: 'hidden', textOverflow: 'ellipsis' }}>{createdLink}</span>
                <button
                  className="icon-btn"
                  onClick={() => {
                    void navigator.clipboard?.writeText(createdLink);
                    onToast('کپی شد');
                  }}
                >
                  <Copy size={14} />
                </button>
              </div>
            )}

            <form onSubmit={(e) => void handleJoinLink(e)} style={{ display: 'flex', gap: 8, marginTop: 8 }}>
              <input
                className="modal-input"
                dir="ltr"
                value={linkInput}
                onChange={(e) => setLinkInput(e.target.value)}
                placeholder="https://meet.bale.ai/xxxx یا شناسه جلسه"
                style={{ flex: 1 }}
              />
              <button className="btn-primary-pill" type="submit" disabled={busy || !linkInput.trim()}>
                <Link2 size={15} /> ورود بومی
              </button>
            </form>
          </div>

          {activeChat && (
            <div className="call-quick-chat">
              <span>گفتگوی فعال: <strong>{activeChat.title}</strong></span>
              <div style={{ display: 'flex', gap: 8 }}>
                <button
                  className="btn-secondary-pill"
                  onClick={() => {
                    onClose();
                    onStartChatCall(activeChat.id, false);
                  }}
                >
                  <Phone size={15} /> تماس صوتی
                </button>
                <button
                  className="btn-primary-pill"
                  onClick={() => {
                    onClose();
                    onStartChatCall(activeChat.id, true);
                  }}
                >
                  <Video size={15} /> تماس تصویری
                </button>
              </div>
            </div>
          )}

          {ongoing.length > 0 && (
            <div>
              <div className="settings-section-title">تماس‌های در حال برگزاری</div>
              <div className="call-log-list">
                {ongoing.map((c) => (
                  <div key={c.call_id} className="call-log-row">
                    <div>
                      <strong>{c.title}</strong>
                      <div style={{ fontSize: '0.75rem', opacity: 0.72 }}>
                        {c.is_group ? 'تماس گروهی / Meet' : 'تماس مستقیم'}
                      </div>
                    </div>
                    <button
                      className="btn-primary-pill"
                      onClick={() => {
                        onJoinCallSession(c);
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

          <div>
            <div className="settings-section-title">تاریخچه تماس‌ها</div>
            {logs.length === 0 ? (
              <div className="empty-inline">تاریخچه تماس ثبت شده‌ای یافت نشد یا در حالت مهمان هستید.</div>
            ) : (
              <div className="call-log-list">
                {logs.map((l) => (
                  <div key={`${l.call_id}-${l.time}`} className="call-log-row">
                    <div>
                      <strong>{l.title}</strong>
                      <div style={{ fontSize: '0.75rem', opacity: 0.72 }}>
                        {l.time} • {l.duration > 0 ? `${l.duration} ثانیه` : 'بی‌پاسخ / کوتاه'}
                      </div>
                    </div>
                    {l.link && (
                      <button
                        className="btn-secondary-pill"
                        onClick={() =>
                          void invoke('open_bale_meet_window', { meetUrl: l.link }).catch((e) =>
                            onToast(String(e)),
                          )
                        }
                      >
                        <ExternalLink size={14} /> لینک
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
