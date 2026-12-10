export interface MediaAttachment {
  kind: 'photo' | 'video' | 'voice' | 'audio' | 'gif' | 'sticker' | 'document' | string;
  file_id: string;
  access_hash: string;
  storage_version?: number | null;
  file_size: number;
  file_name: string;
  mime_type: string;
  thumb_data_url?: string | null;
  width?: number | null;
  height?: number | null;
  duration_secs?: number | null;
}

export interface MediaPayload {
  data_url: string;
  mime_type: string;
  byte_len: number;
}

export interface ReactionItem {
  emoji: string;
  count: number;
  me: boolean;
}

export interface ChatMessage {
  id: string;
  sender: string;
  text: string;
  time: string;
  outgoing: boolean;
  status: string;
  reply_to?: string | null;
  reactions: ReactionItem[];
  is_voice: boolean;
  voice_duration?: string | null;
  media?: MediaAttachment | null;
}

export interface ChatDialog {
  id: string;
  title: string;
  category: 'private' | 'group' | 'channel' | 'bot' | string;
  avatar_initials: string;
  avatar_color: string;
  last_message: string;
  last_time: string;
  unread: number;
  pinned: boolean;
  verified: boolean;
  online: boolean;
  subtitle: string;
  messages: ChatMessage[];
}

export interface AuthStepResponse {
  status: 'otp_sent' | 'needs_password' | 'authenticated' | string;
  transaction_hash?: string | null;
  is_registered?: boolean | null;
  display_name?: string | null;
  user_id?: number | null;
  message: string;
}

export interface BlockedEvent {
  timestamp: string;
  target: string;
  reason: string;
}

export interface PrivacySnapshot {
  blocked_count: number;
  allowed_count: number;
  allowed_hosts: string[];
  blocked_hosts: string[];
  blocked_rpcs: string[];
  recent_blocks: BlockedEvent[];
  ghost_mode: boolean;
  strip_fingerprints: boolean;
}

export interface AppPreferences {
  accent_color: string;
  wallpaper: 'clean' | 'lines' | 'grid' | 'mint' | string;
  font_size: number;
  bubble_radius: number;
  compact_mode: boolean;
  auto_load_media: boolean;
  send_on_enter: boolean;
  sound_enabled: boolean;
}

export interface StoredSession {
  mode: string;
  phone: string;
  jwt_token?: string | null;
  bot_token?: string | null;
  user_id?: number | null;
  display_name?: string | null;
  device_hash_hex: string;
  ghost_mode: boolean;
  strip_fingerprints: boolean;
  theme: 'light' | 'dark' | string;
  prefs: AppPreferences;
}
