import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Room, RoomEvent, Track, type RemoteParticipant } from 'livekit-client';
import {
  Copy,
  ExternalLink,
  Mic,
  MicOff,
  PhoneOff,
  Users,
  Video,
  VideoOff,
} from 'lucide-react';
import type { CallSessionPayload } from '../types';

interface Props {
  callSession: CallSessionPayload;
  onEnded: () => void;
  onToast: (msg: string) => void;
}

export function BaleCallOverlay({ callSession, onEnded, onToast }: Props) {
  const [statusText, setStatusText] = useState('در حال اتصال به سرور تماس بله...');
  const [connected, setConnected] = useState(false);
  const [micEnabled, setMicEnabled] = useState(true);
  const [camEnabled, setCamEnabled] = useState(callSession.video);
  const [elapsed, setElapsed] = useState(0);
  const [participants, setParticipants] = useState<string[]>([]);
  const [hasRemoteVideo, setHasRemoteVideo] = useState(false);

  const roomRef = useRef<Room | null>(null);
  const localVideoRef = useRef<HTMLVideoElement | null>(null);
  const remoteVideoRef = useRef<HTMLVideoElement | null>(null);
  const audioSinkRef = useRef<HTMLDivElement | null>(null);
  const startMsRef = useRef(Date.now());

  useEffect(() => {
    startMsRef.current = Date.now();
    const timer = setInterval(() => {
      setElapsed(Math.floor((Date.now() - startMsRef.current) / 1000));
    }, 1000);
    return () => clearInterval(timer);
  }, [callSession.call_id]);

  useEffect(() => {
    let cancelled = false;
    const room = new Room({ adaptiveStream: true, dynacast: true });
    roomRef.current = room;

    const refreshParticipants = () => {
      const names: string[] = [];
      room.remoteParticipants.forEach((p: RemoteParticipant) => {
        names.push(p.name || p.identity);
      });
      setParticipants(names);
    };

    room.on(RoomEvent.Connected, () => {
      if (cancelled) return;
      setConnected(true);
      setStatusText('متصل به تماس بله');
      refreshParticipants();
    });

    room.on(RoomEvent.ParticipantConnected, refreshParticipants);
    room.on(RoomEvent.ParticipantDisconnected, refreshParticipants);

    room.on(RoomEvent.TrackSubscribed, (track) => {
      if (track.kind === Track.Kind.Audio && audioSinkRef.current) {
        const el = track.attach();
        el.autoplay = true;
        audioSinkRef.current.appendChild(el);
      } else if (track.kind === Track.Kind.Video && remoteVideoRef.current) {
        track.attach(remoteVideoRef.current);
        setHasRemoteVideo(true);
      }
    });

    room.on(RoomEvent.TrackUnsubscribed, (track) => {
      track.detach();
      if (track.kind === Track.Kind.Video) setHasRemoteVideo(false);
    });

    room.on(RoomEvent.LocalTrackPublished, (pub) => {
      if (pub.track && pub.track.kind === Track.Kind.Video && localVideoRef.current) {
        pub.track.attach(localVideoRef.current);
      }
    });

    room.on(RoomEvent.Disconnected, () => {
      if (!cancelled) {
        setConnected(false);
        setStatusText('تماس پایان یافت');
      }
    });

    (async () => {
      if (!callSession.url || !callSession.token) {
        setStatusText('آماده اتصال از طریق پنجره meet.bale.ai');
        return;
      }
      try {
        await room.connect(callSession.url, callSession.token);
        if (cancelled) return;
        try {
          await room.localParticipant.setMicrophoneEnabled(true);
          setMicEnabled(true);
        } catch {
          setMicEnabled(false);
          setStatusText('متصل (بدون میکروفون — حالت شنود)');
        }
        if (callSession.video) {
          try {
            await room.localParticipant.setCameraEnabled(true);
            setCamEnabled(true);
          } catch {
            setCamEnabled(false);
          }
        }
      } catch (err) {
        if (!cancelled) {
          setStatusText(`اتصال مستقیم برقرار نشد: ${String(err).slice(0, 70)}`);
        }
      }
    })();

    return () => {
      cancelled = true;
      void room.disconnect();
      roomRef.current = null;
    };
  }, [callSession.url, callSession.token, callSession.call_id, callSession.video]);

  const toggleMic = async () => {
    const room = roomRef.current;
    if (!room) return;
    const next = !micEnabled;
    try {
      await room.localParticipant.setMicrophoneEnabled(next);
      setMicEnabled(next);
    } catch {
      onToast('میکروفون در دسترس نیست یا دسترسی آن مسدود است');
    }
  };

  const toggleCam = async () => {
    const room = roomRef.current;
    if (!room) return;
    const next = !camEnabled;
    try {
      await room.localParticipant.setCameraEnabled(next);
      setCamEnabled(next);
    } catch {
      onToast('دوربین در دسترس نیست یا دسترسی آن مسدود است');
    }
  };

  const handleHangup = async () => {
    if (roomRef.current) {
      await roomRef.current.disconnect();
    }
    try {
      await invoke('end_bale_call', {
        callId: callSession.call_id,
        durationSecs: elapsed,
        isGroup: callSession.is_group,
        endGroup: false,
      });
    } catch {
      // ignore close errors
    }
    onEnded();
  };

  const mins = Math.floor(elapsed / 60);
  const secs = elapsed % 60;
  const clock = `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;

  return (
    <div className="call-overlay-dock">
      <div className="call-overlay-card">
        <div className="call-overlay-top">
          <div>
            <div style={{ fontWeight: 800, fontSize: '0.96rem' }}>{callSession.title}</div>
            <div style={{ fontSize: '0.74rem', color: 'rgba(255,255,255,0.75)', marginTop: 2 }}>
              {statusText} • <span dir="ltr">{clock}</span>
              {connected && participants.length > 0 && ` • ${participants.length} شرکت‌کننده`}
            </div>
          </div>
          <div style={{ display: 'flex', gap: 6 }}>
            <button
              className="call-top-btn"
              onClick={() => {
                void navigator.clipboard.writeText(callSession.link);
                onToast('لینک جلسه meet.bale.ai کپی شد');
              }}
              title="کپی لینک meet.bale.ai"
            >
              <Copy size={15} />
            </button>
            <button
              className="call-top-btn"
              onClick={() =>
                void invoke('open_bale_meet_window', { meetUrl: callSession.link }).catch((e) =>
                  onToast(String(e))
                )
              }
              title="باز کردن پنجره رسمی meet.bale.ai"
            >
              <ExternalLink size={15} />
            </button>
          </div>
        </div>

        {(hasRemoteVideo || camEnabled) && (
          <div className="call-video-stage">
            <video ref={remoteVideoRef} autoPlay playsInline className="call-remote-video" />
            <video ref={localVideoRef} autoPlay playsInline muted className="call-local-video" />
          </div>
        )}

        {participants.length > 0 && (
          <div className="call-participants-strip">
            <Users size={13} />
            <span>{participants.join('، ')}</span>
          </div>
        )}

        <div ref={audioSinkRef} style={{ display: 'none' }} />

        <div className="call-controls-bar">
          <button
            className={`call-ctrl-btn ${!micEnabled ? 'muted' : ''}`}
            onClick={() => void toggleMic()}
            title={micEnabled ? 'بی‌صدا کردن میکروفون' : 'روشن کردن میکروفون'}
          >
            {micEnabled ? <Mic size={19} /> : <MicOff size={19} />}
          </button>
          <button
            className={`call-ctrl-btn ${!camEnabled ? 'muted' : ''}`}
            onClick={() => void toggleCam()}
            title={camEnabled ? 'خاموش کردن دوربین' : 'روشن کردن دوربین'}
          >
            {camEnabled ? <Video size={19} /> : <VideoOff size={19} />}
          </button>
          <button
            className="call-ctrl-btn hangup"
            onClick={() => void handleHangup()}
            title="پایان تماس"
          >
            <PhoneOff size={19} />
          </button>
        </div>
      </div>
    </div>
  );
}
