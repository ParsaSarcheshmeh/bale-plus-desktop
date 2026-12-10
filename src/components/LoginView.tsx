import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ShieldCheck, ArrowLeft, Bot, Sparkles } from 'lucide-react';
import appIcon from '../assets/app-icon.png';
import type { AuthStepResponse, ChatDialog } from '../types';

interface Props {
  onAuthenticated: (displayName: string, mode: string, dialogs?: ChatDialog[]) => Promise<void> | void;
}

export function LoginView({ onAuthenticated }: Props) {
  const [tab, setTab] = useState<'phone' | 'bot'>('phone');
  const [step, setStep] = useState<'phone' | 'otp' | 'password'>('phone');
  const [phone, setPhone] = useState('');
  const [code, setCode] = useState('');
  const [password, setPassword] = useState('');
  const [txHash, setTxHash] = useState('');
  const [botToken, setBotToken] = useState('');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [info, setInfo] = useState('');

  const handleStartPhone = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    setLoading(true);
    try {
      const res = await invoke<AuthStepResponse>('start_phone_auth', { phone });
      setTxHash(res.transaction_hash ?? '');
      setInfo(res.message);
      setStep('otp');
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  const handleValidateCode = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    setLoading(true);
    try {
      const res = await invoke<AuthStepResponse>('validate_otp_code', {
        transactionHash: txHash,
        code,
        phone,
      });
      if (res.status === 'needs_password') {
        setInfo(res.message);
        setStep('password');
      } else {
        await onAuthenticated(res.display_name || 'کاربر بله', 'user');
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  const handleValidatePassword = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    setLoading(true);
    try {
      const res = await invoke<AuthStepResponse>('validate_2fa_password', {
        transactionHash: txHash,
        password,
        phone,
      });
      await onAuthenticated(res.display_name || 'کاربر بله', 'user');
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  const handleConnectBot = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    setLoading(true);
    try {
      const res = await invoke<AuthStepResponse>('connect_bot_token', { token: botToken });
      await onAuthenticated(res.display_name || 'ربات بله', 'bot');
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  const handlePreview = async () => {
    setLoading(true);
    try {
      const dialogs = await invoke<ChatDialog[]>('enter_preview_mode');
      await onAuthenticated('پیش‌نمایش امن بله', 'preview', dialogs);
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="auth-stage">
      <div className="auth-card">
        <div className="auth-brand">
          <img src={appIcon} alt="Bale" className="bale-logo-badge" style={{ background: 'transparent' }} />
          <div>
            <div className="auth-title">بله دسکتاپ (نسخه حریم خصوصی)</div>
            <div className="auth-sub">کلاینت غیررسمی Rust + gRPC-Web بدون تله‌متری</div>
          </div>
        </div>

        <div className="privacy-pill-banner">
          <ShieldCheck size={17} />
          <span>مسدودسازی خودکار Fanoos، Sentry، Firebase، GTM و Adivery</span>
        </div>

        <div className="auth-tabs">
          <button
            className={`auth-tab ${tab === 'phone' ? 'active' : ''}`}
            onClick={() => {
              setTab('phone');
              setError('');
            }}
          >
            ورود با شماره موبایل
          </button>
          <button
            className={`auth-tab ${tab === 'bot' ? 'active' : ''}`}
            onClick={() => {
              setTab('bot');
              setError('');
            }}
          >
            اتصال با توکن ربات
          </button>
        </div>

        {error && <div className="auth-error">{error}</div>}
        {info && !error && (
          <div className="privacy-pill-banner" style={{ marginBottom: 12 }}>
            <span>{info}</span>
          </div>
        )}

        {tab === 'phone' && step === 'phone' && (
          <form onSubmit={handleStartPhone}>
            <label className="field-label">شماره موبایل ایران</label>
            <input
              className="bale-input"
              dir="ltr"
              placeholder="09123456789"
              value={phone}
              onChange={(e) => setPhone(e.target.value)}
              required
            />
            <button className="btn-primary" type="submit" disabled={loading}>
              <span>{loading ? 'در حال ارسال درخواست امن...' : 'دریافت کد تایید از سرور بله'}</span>
              <ArrowLeft size={17} />
            </button>
          </form>
        )}

        {tab === 'phone' && step === 'otp' && (
          <form onSubmit={handleValidateCode}>
            <label className="field-label">کد تایید ارسال‌شده به {phone}</label>
            <input
              className="bale-input"
              dir="ltr"
              placeholder="کد ۵ یا ۶ رقمی"
              value={code}
              onChange={(e) => setCode(e.target.value)}
              required
            />
            <button className="btn-primary" type="submit" disabled={loading}>
              <span>{loading ? 'در حال بررسی کد...' : 'تایید و ورود'}</span>
              <ArrowLeft size={17} />
            </button>
            <button type="button" className="btn-ghost" onClick={() => setStep('phone')}>
              تغییر شماره موبایل
            </button>
          </form>
        )}

        {tab === 'phone' && step === 'password' && (
          <form onSubmit={handleValidatePassword}>
            <label className="field-label">گذرواژه تایید دو مرحله‌ای</label>
            <input
              className="bale-input"
              type="password"
              dir="ltr"
              placeholder="گذرواژه حساب بله"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              required
            />
            <button className="btn-primary" type="submit" disabled={loading}>
              <span>{loading ? 'در حال بررسی گذرواژه...' : 'ورود به حساب'}</span>
              <ArrowLeft size={17} />
            </button>
          </form>
        )}

        {tab === 'bot' && (
          <form onSubmit={handleConnectBot}>
            <label className="field-label">توکن بازوی بله (@BotFather)</label>
            <input
              className="bale-input"
              dir="ltr"
              placeholder="123456789:xxxxxxxxxxxxxxxxxxxx"
              value={botToken}
              onChange={(e) => setBotToken(e.target.value)}
              required
            />
            <button className="btn-primary" type="submit" disabled={loading}>
              <Bot size={17} />
              <span>{loading ? 'در حال اتصال به tapi.bale.ai...' : 'اتصال ربات'}</span>
            </button>
          </form>
        )}

        <button className="btn-ghost" onClick={handlePreview} disabled={loading}>
          <Sparkles size={15} style={{ verticalAlign: 'middle', marginLeft: 6 }} />
          باز کردن فضای پیش‌نمایش و بررسی طراحی
        </button>
      </div>
    </div>
  );
}
