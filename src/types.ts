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
}
