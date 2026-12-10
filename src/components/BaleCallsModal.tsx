import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  Copy,
  ExternalLink,
  Link2,
  Phone,
  PhoneCall,
  PlusCircle,
  RefreshCw,
  Users,
  Video,
  X,
} from 'lucide-react';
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
  const [generated, setGenerated] = useState<CallSessionPayload | null>(null);
  const [joinInput, setJoinInput] = useState('');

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
      onToast('پنجره امن meet.bale.ai باز شد');
    } catch (err) {
      onToast(String(err));
    }
  };

  const handleGenerateLink = async () => {
    setCreatingLink(true);
    try {
      const res = await invoke<CallSessionPayload>('generate_bale_meet_link', { callId: null });
      setGenerated(res);
      onToast('لینک جلسه meet.bale.ai ساخته شد');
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
    try {
      const res = await invoke<CallSessionPayload>('join_bale_meet_link', { linkOrSlug: raw });
      if (res.url && res.token) {
        onJoinCallSession(res);
        onClose();
      } else {
        await handleOpenMeetWindow(res.link || raw);
      }
    } catch {
      await handleOpenMeetWindow(raw.startsWith('http') ? raw : `https://meet.bale.ai/${raw}`);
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
              <div style={{ fontWeight: 800, fontSize: '0.98rem' }}>تماس‌ها و ملاقات بله (meet.bale.ai)</div>
              <div style={{ fontSize: '0.73rem', color: 'var(--text-secondary)' }}>
                تماس مستقیم صوتی/تصویری و اتاق‌های ویدیویی امن
              </div>
            </div>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
            <button className="icon-btn" onClick={() => void loadData()} title="به‌روزرسانی">
              <RefreshCw size={16} className={loading ? 'spin' : ''} />
            </button>
            <button className="icon-btn" onClick={onClose}>
              <X size={18} />
            </button>
          </div>
        </div>

        <div className="call-hub-body">
          <div className="call-meet-hero">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 10, flexWrap: 'wrap' }}>
              <div>
                <div style={{ fontWeight: 800, fontSize: '0.9rem' }}>اتاق جلسات بله (Bale Meet)</div>
                <div style={{ fontSize: '0.75rem', color: 'var(--text-secondary)', marginTop: 2 }}>
                  ساخت لینک مستقیم `meet.bale.ai` یا ورود به جلسه ویدیویی با رمزنگاری
                </div>
              </div>
              <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                <button
                  className="wp-seed-btn"
                  disabled={creatingLink}
                  onClick={() => void handleGenerateLink()}
                >
                  <PlusCircle size={15} />
                  <span>{creatingLink ? 'در حال ساخت...' : 'ساخت لینک جلسه'}</span>
                </button>
                <button
                  className="wp-seed-btn"
                  onClick={() => void handleOpenMeetWindow('https://meet.bale.ai')}
                >
                  <ExternalLink size={15} />
                  <span>باز کردن meet.bale.ai</span>
                </button>
              </div>
            </div>

            {generated && (
              <div className="call-generated-box">
                <div dir="ltr" style={{ fontSize: '0.8rem', fontWeight: 700, overflowWrap: 'anywhere' }}>
                  {generated.link}
                </div>
                <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
                  <button
                    className="call-mini-btn"
                    onClick={() => {
                      void navigator.clipboard.writeText(generated.link);
                      onToast('لینک meet.bale.ai کپی شد');
                    }}
                  >
                    <Copy size={13} />
                    <span>کپی</span>
                  </button>
                  {generated.url && generated.token && (
                    <button
                      className="call-mini-btn primary"
                      onClick={() => {
                        onJoinCallSession(generated);
                        onClose();
                      }}
                    >
                      <Video size={13} />
                      <span>ورود درون‌برنامه‌ای</span>
                    </button>
                  )}
                  <button
                    className="call-mini-btn"
                    onClick={() => void handleOpenMeetWindow(generated.link)}
                  >
                    <ExternalLink size={13} />
                    <span>پنجره Meet</span>
                  </button>
                </div>
              </div>
            )}

            <form onSubmit={(e) => void handleJoinByInput(e)} className="call-join-form">
              <Link2 size={15} color="var(--text-muted)" />
              <input
                type="text"
                dir="ltr"
                value={joinInput}
                onChange={(e) => setJoinInput(e.target.value)}
                placeholder="https://meet.bale.ai/... یا کد جلسه"
              />
              <button type="submit" className="call-mini-btn primary">
                پیوستن
              </button>
            </form>
          </div>

          {activeChat && (
            <div className="call-section">
              <div className="call-section-title">تماس سریع با گفتگوی فعلی ({activeChat.title})</div>
              <div style={{ display: 'flex', gap: 8 }}>
                <button
                  className="choice-chip"
                  style={{ flex: 1, display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 6 }}
                  onClick={() => {
                    onStartChatCall(activeChat.id, false);
                    onClose();
                  }}
                >
                  <Phone size={15} />
                  <span>تماس صوتی</span>
                </button>
                <button
                  className="choice-chip"
                  style={{ flex: 1, display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 6 }}
                  onClick={() => {
                    onStartChatCall(activeChat.id, true);
                    onClose();
                  }}
                >
                  <Video size={15} />
                  <span>تماس تصویری</span>
                </button>
              </div>
            </div>
          )}

          {ongoing.length > 0 && (
            <div className="call-section">
              <div className="call-section-title">تماس‌های گروهی در حال اجرا ({ongoing.length})</div>
              <div className="call-list">
                {ongoing.map((c) => (
                  <div key={c.call_id || c.room} className="call-row">
                    <div className="call-row-badge live">
                      <Users size={15} />
                    </div>
                    <div className="call-row-meta">
                      <div className="call-row-title">{c.title}</div>
                      <div className="call-row-sub">{c.video ? 'جلسه تصویری زنده' : 'گفتگوی صوتی زنده'}</div>
                    </div>
                    <button
                      className="call-mini-btn primary"
                      onClick={() => {
                        if (c.url && c.token) {
                          onJoinCallSession(c);
                          onClose();
                        } else {
                          void invoke<CallSessionPayload>('join_bale_group_call', { callId: c.call_id })
                            .then((joined) => {
                              onJoinCallSession(joined);
                              onClose();
                            })
                            .catch((err) => onToast(String(err)));
                        }
                      }}
                    >
                      پیوستن
                    </button>
                  </div>
                ))}
              </div>
            </div>
          )}

          <div className="call-section">
            <div className="call-section-title">تاریخچه تماس‌های اخیر</div>
            {logs.length === 0 ? (
              <div className="call-empty">
                {loading ? 'در حال دریافت تاریخچه تماس‌ها...' : 'تاریخچه تماس فعالی یافت نشد یا هنوز تماسی برقرار نشده است'}
              </div>
            ) : (
              <div className="call-list">
                {logs.map((item, idx) => (
                  <div key={`${item.call_id}-${idx}`} className="call-row">
                    <div className="call-row-badge">
                      <PhoneCall size={15} />
                    </div>
                    <div className="call-row-meta">
                      <div className="call-row-title">{item.title}</div>
                      <div className="call-row-sub">
                        {item.time} • مدت: {formatDuration(item.duration)}
                        {item.is_group ? ' • تماس گروهی' : ''}
                      </div>
                    </div>
                    <div style={{ display: 'flex', gap: 6 }}>
                      {item.link && (
                        <button
                          className="call-mini-btn"
                          onClick={() => void handleOpenMeetWindow(item.link)}
                          title="باز کردن لینک meet.bale.ai"
                        >
                          <ExternalLink size={13} />
                        </button>
                      )}
                      {item.peer_chat_id && (
                        <button
                          className="call-mini-btn"
                          onClick={() => {
                            onStartChatCall(item.peer_chat_id, false);
                            onClose();
                          }}
                          title="تماس مجدد"
                        >
                          <Phone size={13} />
                        </button>
                      )}
                    </div>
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
