import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Download, FileText, Film, Image as ImageIcon, Loader2, Music, Play } from 'lucide-react';
import type { MediaAttachment, MediaPayload } from '../types';

interface Props {
  media: MediaAttachment;
  autoLoad: boolean;
  onOpenLightbox: (src: string, fileName: string) => void;
  onToast: (msg: string) => void;
}

function formatBytes(n: number): string {
  if (!n || n <= 0) return 'فایل';
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(1)} MB`;
}

export function MediaBubble({ media, autoLoad, onOpenLightbox, onToast }: Props) {
  const [loadedSrc, setLoadedSrc] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [err, setErr] = useState('');

  const canFetchRemote = media.file_id !== '0' && media.file_id !== '';
  const isVisual = media.kind === 'photo' || media.kind === 'gif' || media.kind === 'sticker';
  const isAudio = media.kind === 'voice' || media.kind === 'audio';
  const isVideo = media.kind === 'video';

  const loadRemote = async () => {
    if (!canFetchRemote || loading || loadedSrc) return;
    setLoading(true);
    setErr('');
    try {
      const payload = await invoke<MediaPayload>('fetch_bale_media', {
        fileId: media.file_id,
        accessHash: media.access_hash,
        storageVersion: media.storage_version ?? null,
        mimeHint: media.mime_type,
      });
      setLoadedSrc(payload.data_url);
    } catch (e) {
      setErr(String(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (autoLoad && isVisual && canFetchRemote && !loadedSrc) {
      void loadRemote();
    }
  }, [media.file_id, autoLoad]);

  const handleDownload = async () => {
    if (!canFetchRemote) {
      onToast('در حالت پیش‌نمایش فایل محلی است');
      return;
    }
    setSaving(true);
    try {
      const savedPath = await invoke<string>('save_bale_file', {
        fileId: media.file_id,
        accessHash: media.access_hash,
        storageVersion: media.storage_version ?? null,
        fileName: media.file_name,
      });
      onToast(`ذخیره شد در: ${savedPath}`);
    } catch (e) {
      onToast(String(e));
    } finally {
      setSaving(false);
    }
  };

  if (isVisual) {
    const displaySrc = loadedSrc || media.thumb_data_url || null;
    const isSticker = media.kind === 'sticker';
    return (
      <div className={`media-visual-wrap ${isSticker ? 'sticker' : ''}`}>
        {displaySrc ? (
          <div className="media-img-frame" onClick={() => loadedSrc && onOpenLightbox(loadedSrc, media.file_name)}>
            <img
              src={displaySrc}
              alt={media.file_name}
              className={`media-img ${!loadedSrc && media.thumb_data_url ? 'thumb-blur' : ''}`}
            />
            {loading && (
              <div className="media-overlay-badge">
                <Loader2 size={16} className="spin" />
              </div>
            )}
            {!loadedSrc && !loading && canFetchRemote && (
              <button className="media-load-btn" onClick={(e) => { e.stopPropagation(); void loadRemote(); }}>
                <Download size={14} />
                <span>بارگذاری ({formatBytes(media.file_size)})</span>
              </button>
            )}
          </div>
        ) : (
          <button className="file-card" onClick={() => void loadRemote()}>
            <div className="file-icon-box">
              {loading ? <Loader2 size={18} className="spin" /> : <ImageIcon size={18} />}
            </div>
            <div className="file-meta">
              <div className="file-name">{media.file_name || 'تصویر'}</div>
              <div className="file-sub">{err || `برای بارگذاری کلیک کنید • ${formatBytes(media.file_size)}`}</div>
            </div>
          </button>
        )}
      </div>
    );
  }

  if (isVideo) {
    return (
      <div className="media-visual-wrap">
        {loadedSrc ? (
          <video controls src={loadedSrc} className="media-video" />
        ) : (
          <div className="file-card" onClick={() => void loadRemote()}>
            <div className="file-icon-box">
              {loading ? <Loader2 size={18} className="spin" /> : <Film size={18} />}
            </div>
            <div className="file-meta">
              <div className="file-name">{media.file_name || 'ویدیو'}</div>
              <div className="file-sub">
                {err || `پخش ویدیو • ${formatBytes(media.file_size)}`}
              </div>
            </div>
            <button type="button" className="icon-btn" onClick={(e) => { e.stopPropagation(); void handleDownload(); }}>
              <Download size={16} />
            </button>
          </div>
        )}
      </div>
    );
  }

  if (isAudio) {
    return (
      <div className="media-audio-wrap">
        {loadedSrc ? (
          <audio controls src={loadedSrc} className="media-audio" />
        ) : (
          <div className="voice-bar">
            <button type="button" className="voice-play-btn" onClick={() => void loadRemote()} title="بارگذاری و پخش">
              {loading ? <Loader2 size={14} className="spin" /> : <Play size={14} fill="#fff" />}
            </button>
            <div className="voice-waves">
              {[8, 16, 12, 20, 14, 9, 18, 22, 13, 17, 10, 15].map((h, idx) => (
                <span key={idx} style={{ height: h }} />
              ))}
            </div>
            <span style={{ fontSize: '0.74rem', color: 'var(--text-secondary)' }}>
              {media.duration_secs ? `${Math.floor(media.duration_secs / 60)}:${String(media.duration_secs % 60).padStart(2, '0')}` : formatBytes(media.file_size)}
            </span>
            <Music size={14} color="var(--text-muted)" />
          </div>
        )}
      </div>
    );
  }

  return (
    <div className="file-card" onClick={() => void handleDownload()}>
      <div className="file-icon-box">
        {saving ? <Loader2 size={18} className="spin" /> : <FileText size={18} />}
      </div>
      <div className="file-meta">
        <div className="file-name">{media.file_name || 'فایل پیوست'}</div>
        <div className="file-sub">
          {formatBytes(media.file_size)} • {media.mime_type.split('/').pop()?.toUpperCase() || 'FILE'}
        </div>
      </div>
      <button type="button" className="file-dl-btn" title="ذخیره در Downloads">
        <Download size={15} />
      </button>
    </div>
  );
}
