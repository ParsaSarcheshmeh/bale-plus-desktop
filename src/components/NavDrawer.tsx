import {
  Bookmark,
  CreditCard,
  LogOut,
  Moon,
  Phone,
  Receipt,
  Settings,
  ShieldCheck,
  Smartphone,
  Sun,
  Users,
  Video,
  Wallet,
  X,
} from 'lucide-react';
import appIcon from '../assets/app-icon.png';
import type { PrivacySnapshot, StoredSession } from '../types';

interface Props {
  open: boolean;
  session: StoredSession;
  privacy: PrivacySnapshot | null;
  theme: 'light' | 'dark';
  onClose: () => void;
  onToggleTheme: () => void;
  onOpenSaved: () => void;
  onFocusChats: () => void;
  onOpenCalls: () => void;
  onOpenSettings: () => void;
  onOpenPrivacy: () => void;
  onServiceToast: (msg: string) => void;
  onLogout: () => void;
}

export function NavDrawer({
  open,
  session,
  privacy,
  theme,
  onClose,
  onToggleTheme,
  onOpenSaved,
  onFocusChats,
  onOpenCalls,
  onOpenSettings,
  onOpenPrivacy,
  onServiceToast,
  onLogout,
}: Props) {
  if (!open) return null;

  const words = (session.display_name || 'بله').trim().split(/\s+/).filter(Boolean);
  const initials =
    words.length >= 2
      ? `${words[0][0] ?? ''}${words[1][0] ?? ''}`
      : (words[0]?.[0] ?? 'ب').toUpperCase();

  return (
    <div className="tg-drawer-backdrop" onClick={onClose}>
      <aside className="tg-nav-drawer" onClick={(e) => e.stopPropagation()}>
        <div className="tg-nav-hero">
          <div className="tg-nav-hero-top">
            <div className="tg-nav-avatar">{initials}</div>
            <div style={{ display: 'flex', gap: 6 }}>
              <button className="tg-hero-icon-btn" onClick={onToggleTheme} title="تغییر تم روز/شب">
                {theme === 'light' ? <Moon size={17} /> : <Sun size={17} />}
              </button>
              <button className="tg-hero-icon-btn" onClick={onClose} title="بستن">
                <X size={17} />
              </button>
            </div>
          </div>
          <div className="tg-nav-name">{session.display_name || 'کاربر بله'}</div>
          <div className="tg-nav-sub">
            {session.phone ? `+${session.phone.replace(/^\+/, '')}` : session.mode === 'bot' ? 'نشست ربات بله' : 'نشست پیش‌نمایش امن'}
          </div>
        </div>

        <div className="tg-nav-list">
          <button
            className="tg-nav-item"
            onClick={() => {
              onOpenSaved();
              onClose();
            }}
          >
            <Bookmark size={19} />
            <span>پیام‌های ذخیره‌شده</span>
          </button>

          <button
            className="tg-nav-item"
            onClick={() => {
              onFocusChats();
              onClose();
            }}
          >
            <Users size={19} />
            <span>همه گفتگوها</span>
          </button>

          <button
            className="tg-nav-item"
            onClick={() => {
              onClose();
              onOpenCalls();
            }}
          >
            <Phone size={19} />
            <span>تماس‌ها و ملاقات (meet.bale.ai)</span>
            <Video size={14} style={{ marginRight: 'auto', opacity: 0.7 }} />
          </button>

          <button
            className="tg-nav-item"
            onClick={() => {
              onClose();
              onOpenPrivacy();
            }}
          >
            <ShieldCheck size={19} />
            <span>سپر حریم خصوصی</span>
            <span className="tg-nav-badge">{privacy?.blocked_count ?? 0}</span>
          </button>

          <button
            className="tg-nav-item"
            onClick={() => {
              onClose();
              onOpenSettings();
            }}
          >
            <Settings size={19} />
            <span>تنظیمات</span>
          </button>

          <div className="tg-nav-divider" />
          <div className="tg-nav-section-label">خدمات سریع بله</div>

          <button className="tg-nav-item" onClick={() => onServiceToast('انتقال کارت‌به‌کارت مستقیم بدون ردیاب')}>
            <CreditCard size={18} />
            <span>کارت به کارت</span>
          </button>
          <button className="tg-nav-item" onClick={() => onServiceToast('خرید شارژ و بسته اینترنت')}>
            <Smartphone size={18} />
            <span>شارژ و بسته</span>
          </button>
          <button className="tg-nav-item" onClick={() => onServiceToast('استعلام و پرداخت قبوض')}>
            <Receipt size={18} />
            <span>پرداخت قبض</span>
          </button>
          <button className="tg-nav-item" onClick={() => onServiceToast('کیف پول امن بله')}>
            <Wallet size={18} />
            <span>کیف پول</span>
          </button>

          <div className="tg-nav-divider" />

          <button
            className="tg-nav-item danger"
            onClick={() => {
              onClose();
              onLogout();
            }}
          >
            <LogOut size={19} />
            <span>خروج امن و پاک‌سازی</span>
          </button>
        </div>

        <div className="tg-nav-foot">
          <img src={appIcon} alt="Bale" style={{ width: 20, height: 20, borderRadius: 6 }} />
          <span>بله دسکتاپ غیررسمی • ضدتله‌متری</span>
        </div>
      </aside>
    </div>
  );
}
