import { invoke } from '@tauri-apps/api/core';
import {
  isBrowserSupported,
  Participant,
  RemoteTrack,
  Room,
  RoomEvent,
  Track,
} from 'livekit-client';
import {
  Copy,
  ExternalLink,
  Maximize2,
  Mic,
  MicOff,
  Minimize2,
  MonitorUp,
  PhoneOff,
  SlidersHorizontal,
  Users,
  Video,
  VideoOff,
  Volume2,
} from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { CallSessionPayload } from '../types';

interface Props {
  callSession: CallSessionPayload;
  onEnded: () => void;
  onToast: (msg: string) => void;
}

interface RemoteTile {
  sid: string;
  name: string;
  videoTrack: RemoteTrack | null;
  screenTrack: RemoteTrack | null;
  hasAudio: boolean;
  isSpeaking: boolean;
}

function RemoteVideoSurface({ track, className }: { track: RemoteTrack; className?: string }) {
  const ref = useRef<HTMLVideoElement>(null);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    track.attach(el);
    return () => {
      track.detach(el);
    };
  }, [track]);

  return <video ref={ref} autoPlay playsInline className={className} />;
}

export function BaleCallOverlay({ callSession, onEnded, onToast }: Props) {
  const [status, setStatus] = useState<'connecting' | 'connected' | 'error'>('connecting');
  const [errorMsg, setErrorMsg] = useState('');
  const [micOn, setMicOn] = useState(false);
  const [camOn, setCamOn] = useState(false);
  const [screenOn, setScreenOn] = useState(false);
  const [speakerMuted, setSpeakerMuted] = useState(false);
  const [isExpanded, setIsExpanded] = useState(callSession.video || callSession.is_group);
  const [showDevices, setShowDevices] = useState(false);
  const [meetLink, setMeetLink] = useState(callSession.link || '');
  const [elapsed, setElapsed] = useState(0);
  const [tiles, setTiles] = useState<RemoteTile[]>([]);
  const [audioInputs, setAudioInputs] = useState<MediaDeviceInfo[]>([]);
  const [videoInputs, setVideoInputs] = useState<MediaDeviceInfo[]>([]);
  const [selectedMic, setSelectedMic] = useState('');
  const [selectedCam, setSelectedCam] = useState('');

  const localVideoRef = useRef<HTMLVideoElement>(null);
  const audioContainerRef = useRef<HTMLDivElement>(null);
  const roomRef = useRef<Room | null>(null);
  const startedAtRef = useRef(Date.now());
  const speakerIdsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    setMeetLink(callSession.link || '');
  }, [callSession.link]);

  useEffect(() => {
    const t = window.setInterval(() => {
      setElapsed(Math.floor((Date.now() - startedAtRef.current) / 1000));
    }, 1000);
    return () => window.clearInterval(t);
  }, []);

  useEffect(() => {
    let cancelled = false;

    const refreshDevices = async () => {
      try {
        const mics = await Room.getLocalDevices('audioinput', false);
        const cams = await Room.getLocalDevices('videoinput', false);
        if (!cancelled) {
          setAudioInputs(mics);
          setVideoInputs(cams);
        }
      } catch {
        // Device enumeration optional if restricted
      }
    };

    const syncRemoteTiles = (room: Room) => {
      if (cancelled) return;
      const list: RemoteTile[] = Array.from(room.remoteParticipants.values()).map((p) => {
        let videoTrack: RemoteTrack | null = null;
        let screenTrack: RemoteTrack | null = null;
        let hasAudio = false;
        for (const pub of p.trackPublications.values()) {
          if (!pub.isSubscribed || !pub.track) continue;
          const rt = pub.track as RemoteTrack;
          if (pub.kind === Track.Kind.Audio) {
            hasAudio = true;
          } else if (pub.kind === Track.Kind.Video) {
            if (pub.source === Track.Source.ScreenShare) {
              screenTrack = rt;
            } else {
              videoTrack = rt;
            }
          }
        }
        return {
          sid: p.sid,
          name: p.name || p.identity || 'کاربر بله',
          videoTrack,
          screenTrack,
          hasAudio,
          isSpeaking: speakerIdsRef.current.has(p.sid),
        };
      });
      setTiles(list);
    };

    async function connectLiveKit() {
      if (!callSession.url || !callSession.token) {
        setStatus('error');
        setErrorMsg('توکن یا نشانی LiveKit برای این تماس موجود نیست؛ پنجره وب Meet را باز کنید.');
        return;
      }

      if (typeof RTCPeerConnection === 'undefined' || !isBrowserSupported()) {
        setStatus('error');
        setErrorMsg(
          'WebRTC یا RTCPeerConnection در مرورگر فعلی فعال نیست. می‌توانید پنجره بومی meet.bale.ai را باز کنید.',
        );
        return;
      }

      const room = new Room({
        adaptiveStream: true,
        dynacast: true,
      });
      roomRef.current = room;

      room.on(RoomEvent.ParticipantConnected, () => syncRemoteTiles(room));
      room.on(RoomEvent.ParticipantDisconnected, () => syncRemoteTiles(room));
      room.on(RoomEvent.TrackMuted, () => syncRemoteTiles(room));
      room.on(RoomEvent.TrackUnmuted, () => syncRemoteTiles(room));

      room.on(RoomEvent.ActiveSpeakersChanged, (speakers: Participant[]) => {
        speakerIdsRef.current = new Set(speakers.map((s) => s.sid));
        syncRemoteTiles(room);
      });

      room.on(RoomEvent.TrackSubscribed, (track) => {
        if (track.kind === Track.Kind.Audio) {
          const el = track.attach() as HTMLAudioElement;
          el.autoplay = true;
          el.muted = speakerMuted;
          audioContainerRef.current?.appendChild(el);
        }
        syncRemoteTiles(room);
      });

      room.on(RoomEvent.TrackUnsubscribed, (track) => {
        if (track.kind === Track.Kind.Audio) {
          track.detach().forEach((el) => el.remove());
        }
        syncRemoteTiles(room);
      });

      room.on(RoomEvent.LocalTrackPublished, (pub) => {
        if (pub.kind === Track.Kind.Video && pub.source === Track.Source.Camera && localVideoRef.current) {
          pub.track?.attach(localVideoRef.current);
        }
        if (pub.source === Track.Source.ScreenShare) {
          setScreenOn(true);
        }
      });

      room.on(RoomEvent.LocalTrackUnpublished, (pub) => {
        if (pub.source === Track.Source.ScreenShare) {
          setScreenOn(false);
        }
        if (pub.source === Track.Source.Camera && localVideoRef.current) {
          pub.track?.detach(localVideoRef.current);
        }
      });

      room.on(RoomEvent.Disconnected, () => {
        if (!cancelled) {
          onToast('تماس پایان یافت');
          onEnded();
        }
      });

      try {
        await room.connect(callSession.url, callSession.token, { autoSubscribe: true });
        if (cancelled) {
          await room.disconnect();
          return;
        }
        setStatus('connected');
        syncRemoteTiles(room);
        await refreshDevices();

        try {
          await room.localParticipant.setMicrophoneEnabled(true);
          if (!cancelled) setMicOn(true);
        } catch {
          if (!cancelled) {
            setMicOn(false);
            onToast('میکروفون در دسترس نبود؛ اتصال در حالت شنونده برقرار شد');
          }
        }

        if (callSession.video) {
          try {
            await room.localParticipant.setCameraEnabled(true);
            if (!cancelled) setCamOn(true);
          } catch {
            if (!cancelled) setCamOn(false);
          }
        }
      } catch (err) {
        if (!cancelled) {
          setStatus('error');
          setErrorMsg(String(err));
        }
      }
    }

    void connectLiveKit();

    return () => {
      cancelled = true;
      const r = roomRef.current;
      roomRef.current = null;
      if (r) {
        void r.disconnect();
      }
      if (audioContainerRef.current) {
        audioContainerRef.current.innerHTML = '';
      }
    };
  }, [callSession.call_id, callSession.token, callSession.url, callSession.video]);

  const toggleSpeakerMute = () => {
    const next = !speakerMuted;
    setSpeakerMuted(next);
    if (audioContainerRef.current) {
      audioContainerRef.current.querySelectorAll('audio').forEach((el) => {
        el.muted = next;
      });
    }
  };

  const toggleMic = async () => {
    const r = roomRef.current;
    if (!r) return;
    try {
      const next = !micOn;
      await r.localParticipant.setMicrophoneEnabled(next);
      setMicOn(next);
    } catch {
      onToast('دسترسی به میکروفون در دسترس نیست');
    }
  };

  const toggleCam = async () => {
    const r = roomRef.current;
    if (!r) return;
    try {
      const next = !camOn;
      await r.localParticipant.setCameraEnabled(next);
      setCamOn(next);
    } catch {
      onToast('دوربین در دسترس نیست');
    }
  };

  const toggleScreenShare = async () => {
    const r = roomRef.current;
    if (!r) return;
    try {
      const next = !screenOn;
      await r.localParticipant.setScreenShareEnabled(next);
      setScreenOn(next);
    } catch {
      onToast('اشتراک‌گذاری صفحه در این وب‌ویو لغو شد یا پشتیبانی نمی‌شود');
    }
  };

  const switchMicDevice = async (deviceId: string) => {
    setSelectedMic(deviceId);
    const r = roomRef.current;
    if (!r || !deviceId) return;
    try {
      await r.switchActiveDevice('audioinput', deviceId);
      onToast('میکروفون تغییر یافت');
    } catch (e) {
      onToast(String(e));
    }
  };

  const switchCamDevice = async (deviceId: string) => {
    setSelectedCam(deviceId);
    const r = roomRef.current;
    if (!r || !deviceId) return;
    try {
      await r.switchActiveDevice('videoinput', deviceId);
      onToast('دوربین تغییر یافت');
    } catch (e) {
      onToast(String(e));
    }
  };

  const handleCopyOrCreateLink = async () => {
    let target = meetLink;
    if (!target) {
      try {
        const res = await invoke<CallSessionPayload>('generate_bale_meet_link', {
          callId: callSession.call_id,
        });
        target = res.link || 'https://meet.bale.ai';
        setMeetLink(target);
      } catch (e) {
        onToast(String(e));
        return;
      }
    }
    try {
      await navigator.clipboard.writeText(target);
      onToast('لینک Bale Meet کپی شد');
    } catch {
      onToast(target);
    }
  };

  const handleHangup = async () => {
    try {
      await roomRef.current?.disconnect();
    } catch {
      // ignore disconnect errors
    }
    try {
      await invoke('end_bale_call', {
        callId: callSession.call_id,
        durationSecs: elapsed,
        isGroup: callSession.is_group,
        endGroup: false,
      });
    } catch {
      // ignore network close errors
    }
    onEnded();
  };

  const formatDuration = (s: number) => {
    const m = Math.floor(s / 60);
    const sec = s % 60;
    return `${String(m).padStart(2, '0')}:${String(sec).padStart(2, '0')}`;
  };

  const speakerCount = tiles.filter((t) => t.isSpeaking).length;

  return (
    <div className={`call-overlay-dock ${isExpanded ? 'expanded' : ''}`}>
      <div className={`call-overlay-card ${isExpanded ? 'expanded' : ''}`}>
        <div className="call-overlay-top">
          <div>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
              <strong style={{ fontSize: '0.94rem' }}>
                {callSession.title || 'جلسه بومی Bale Meet'}
              </strong>
              <span className="call-live-pill">
                {status === 'connected' ? 'زنده' : status === 'connecting' ? 'اتصال...' : 'وب / خطا'}
              </span>
            </div>
            <div style={{ fontSize: '0.75rem', opacity: 0.78, marginTop: 2 }}>
              {status === 'connecting' && 'در حال اتصال رمزنگاری‌شده به LiveKit...'}
              {status === 'connected' &&
                `${formatDuration(elapsed)} • ${tiles.length + 1} شرکت‌کننده${speakerCount > 0 ? ' • صدا فعال' : ''}`}
              {status === 'error' && 'حالت جایگزین پنجره meet.bale.ai آماده است'}
            </div>
          </div>

          <div style={{ display: 'flex', gap: 6 }}>
            <button
              className="call-top-btn"
              onClick={() => void handleCopyOrCreateLink()}
              title="کپی یا ساخت لینک Bale Meet"
            >
              <Copy size={14} />
            </button>
            <button
              className="call-top-btn"
              onClick={() => setIsExpanded((v) => !v)}
              title={isExpanded ? 'حالت جمع‌وجور' : 'بزرگ‌نمایی صحنه جلسه'}
            >
              {isExpanded ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
            </button>
            <button
              className="call-top-btn"
              onClick={() =>
                void invoke('open_bale_meet_window', {
                  meetUrl: meetLink || callSession.link || 'https://meet.bale.ai',
                }).catch((e) => onToast(String(e)))
              }
              title="باز کردن در پنجره کامل meet.bale.ai"
            >
              <ExternalLink size={14} />
            </button>
          </div>
        </div>

        <div ref={audioContainerRef} style={{ display: 'none' }} />

        {status === 'error' && (
          <div className="call-error-banner">
            <div>{errorMsg}</div>
            <button
              className="btn-primary-pill"
              style={{ marginTop: 8, padding: '6px 12px', fontSize: '0.78rem' }}
              onClick={() =>
                void invoke('open_bale_meet_window', {
                  meetUrl: meetLink || callSession.link || 'https://meet.bale.ai',
                }).catch((e) => onToast(String(e)))
              }
            >
              باز کردن پنجره بومی meet.bale.ai (با WebRTC فعال)
            </button>
          </div>
        )}

        <div className={`call-video-stage ${isExpanded ? 'expanded' : ''}`}>
          {tiles.length === 0 ? (
            <div className="call-stage-empty">
              <div className="call-avatar-pulse">
                {(callSession.title || 'ب').slice(0, 2)}
              </div>
              <div style={{ fontSize: '0.84rem', opacity: 0.9 }}>
                {status === 'connected'
                  ? 'در انتظار پیوستن سایر شرکت‌کنندگان به جلسه...'
                  : 'برقراری ارتباط با سرور رسانه بله...'}
              </div>
              {meetLink && (
                <div style={{ fontSize: '0.73rem', opacity: 0.65, direction: 'ltr' }}>{meetLink}</div>
              )}
            </div>
          ) : (
            <div
              className={`call-tile-grid ${tiles.length === 1 ? 'single' : tiles.length <= 4 ? 'quad' : 'many'}`}
            >
              {tiles.map((tile) => {
                const activeTrack = tile.screenTrack || tile.videoTrack;
                return (
                  <div
                    key={tile.sid}
                    className={`call-participant-tile ${tile.isSpeaking ? 'speaking' : ''}`}
                  >
                    {activeTrack ? (
                      <RemoteVideoSurface track={activeTrack} className="call-remote-video" />
                    ) : (
                      <div className="call-tile-placeholder">
                        <div className="call-avatar-pulse small">{tile.name.slice(0, 2)}</div>
                      </div>
                    )}
                    <div className="call-tile-label">
                      <span>{tile.name}</span>
                      {tile.screenTrack && <span className="call-screen-tag">صفحه</span>}
                    </div>
                  </div>
                );
              })}
            </div>
          )}

          <video
            ref={localVideoRef}
            autoPlay
            muted
            playsInline
            className="call-local-video"
            style={{ display: camOn ? 'block' : 'none' }}
          />
        </div>

        <div className="call-participants-strip">
          <Users size={14} />
          <span>
            {tiles.length > 0
              ? `حاضرین: شما، ${tiles.map((t) => t.name).join('، ')}`
              : 'اتاق بومی LiveKit آماده است'}
          </span>
        </div>

        {showDevices && (
          <div className="call-device-panel">
            <label className="call-device-row">
              <span>میکروفون:</span>
              <select
                value={selectedMic}
                onChange={(e) => void switchMicDevice(e.target.value)}
              >
                <option value="">پیش‌فرض سیستم</option>
                {audioInputs.map((d) => (
                  <option key={d.deviceId} value={d.deviceId}>
                    {d.label || `میکروفون ${d.deviceId.slice(0, 6)}`}
                  </option>
                ))}
              </select>
            </label>
            <label className="call-device-row">
              <span>دوربین:</span>
              <select
                value={selectedCam}
                onChange={(e) => void switchCamDevice(e.target.value)}
              >
                <option value="">پیش‌فرض سیستم</option>
                {videoInputs.map((d) => (
                  <option key={d.deviceId} value={d.deviceId}>
                    {d.label || `دوربین ${d.deviceId.slice(0, 6)}`}
                  </option>
                ))}
              </select>
            </label>
          </div>
        )}

        <div className="call-controls-bar">
          <button
            className={`call-ctrl-btn ${!micOn ? 'muted' : ''}`}
            onClick={() => void toggleMic()}
            title={micOn ? 'قطع میکروفون' : 'وصل میکروفون'}
          >
            {micOn ? <Mic size={18} /> : <MicOff size={18} />}
          </button>
          <button
            className={`call-ctrl-btn ${!camOn ? 'muted' : ''}`}
            onClick={() => void toggleCam()}
            title={camOn ? 'خاموش کردن دوربین' : 'روشن کردن دوربین'}
          >
            {camOn ? <Video size={18} /> : <VideoOff size={18} />}
          </button>
          <button
            className={`call-ctrl-btn ${screenOn ? 'active' : ''}`}
            onClick={() => void toggleScreenShare()}
            title={screenOn ? 'توقف اشتراک‌گذاری صفحه' : 'اشتراک‌گذاری صفحه'}
          >
            <MonitorUp size={18} />
          </button>
          <button
            className={`call-ctrl-btn ${speakerMuted ? 'muted' : ''}`}
            onClick={toggleSpeakerMute}
            title={speakerMuted ? 'وصل صدای دریافتی' : 'بی‌صدا کردن بلندگو'}
          >
            <Volume2 size={18} />
          </button>
          <button
            className={`call-ctrl-btn ${showDevices ? 'active' : ''}`}
            onClick={() => setShowDevices((v) => !v)}
            title="انتخاب میکروفون و دوربین"
          >
            <SlidersHorizontal size={17} />
          </button>
          <button
            className="call-ctrl-btn hangup"
            onClick={() => void handleHangup()}
            title="پایان تماس"
          >
            <PhoneOff size={18} />
          </button>
        </div>
      </div>
    </div>
  );
}
