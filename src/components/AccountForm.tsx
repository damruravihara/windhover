import { CircleNotch, Eye, EyeSlash, ShieldCheck } from "@phosphor-icons/react";
import { useState, type FormEvent } from "react";
import { api, errorMessage } from "../lib/api";
import type { Account, AddAccountInput } from "../types";

type PresetId = "gmail" | "fastmail" | "icloud" | "custom";

const PRESETS: Record<
  PresetId,
  { label: string; imapHost: string; smtpHost: string }
> = {
  gmail: { label: "Gmail", imapHost: "imap.gmail.com", smtpHost: "smtp.gmail.com" },
  fastmail: { label: "Fastmail", imapHost: "imap.fastmail.com", smtpHost: "smtp.fastmail.com" },
  icloud: { label: "iCloud", imapHost: "imap.mail.me.com", smtpHost: "smtp.mail.me.com" },
  custom: { label: "", imapHost: "", smtpHost: "" },
};

const APP_PASSWORDS_URL = "https://myaccount.google.com/apppasswords";

interface AccountFormProps {
  /** Gmail needs only an address and an app password; servers are fixed. */
  kind: "gmail" | "imap";
  onAdded: (account: Account) => void;
}

export function AccountForm({ kind, onAdded }: AccountFormProps) {
  const gmail = kind === "gmail";
  const initial = PRESETS[gmail ? "gmail" : "custom"];
  const [preset, setPreset] = useState<PresetId>(gmail ? "gmail" : "custom");
  const [form, setForm] = useState({
    label: initial.label,
    ownerName: "",
    email: "",
    username: "",
    password: "",
    imapHost: initial.imapHost,
    imapPort: "993",
    smtpHost: initial.smtpHost,
    smtpPort: "587",
  });
  const [showPassword, setShowPassword] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);

  const updateForm = (patch: Partial<typeof form>) => {
    setForm((current) => ({ ...current, ...patch }));
    setFormError(null);
  };

  const choosePreset = (id: PresetId) => {
    const autoLabel = Object.values(PRESETS).some((entry) => entry.label === form.label);
    updateForm({
      label: autoLabel ? PRESETS[id].label : form.label,
      imapHost: PRESETS[id].imapHost,
      smtpHost: PRESETS[id].smtpHost,
      imapPort: "993",
      smtpPort: "587",
    });
    setPreset(id);
  };

  const validate = (): string | null => {
    if (!form.label.trim()) return "Give this mailbox a short name, such as Work or Personal.";
    if (!form.ownerName.trim()) return "Add the name you want people to see on messages you send.";
    if (!form.email.trim() || !form.email.includes("@")) return "Enter a valid email address.";
    if (!form.imapHost.trim() || !form.smtpHost.trim()) return "Add both an IMAP and an SMTP server.";
    if (!form.password) return "Add an app password from your mail provider.";
    for (const [name, value] of [["IMAP", form.imapPort], ["SMTP", form.smtpPort]]) {
      const port = Number(value);
      if (!Number.isInteger(port) || port < 1 || port > 65535) {
        return `The ${name} port must be a number between 1 and 65535.`;
      }
    }
    return null;
  };

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (submitting) return;
    const validation = validate();
    if (validation) {
      setFormError(validation);
      return;
    }
    const request: AddAccountInput = {
      label: form.label.trim(),
      ownerName: form.ownerName.trim(),
      email: form.email.trim(),
      username: form.username.trim() || form.email.trim(),
      // Google shows app passwords in groups of four; the spaces are not part of it.
      password: gmail ? form.password.replace(/\s+/g, "") : form.password,
      imapHost: form.imapHost.trim(),
      imapPort: Number(form.imapPort),
      smtpHost: form.smtpHost.trim(),
      smtpPort: Number(form.smtpPort),
    };
    setSubmitting(true);
    setFormError(null);
    try {
      onAdded(await api.addAccount(request));
    } catch (error) {
      setFormError(errorMessage(error));
      setSubmitting(false);
    }
  };

  const serverRow = (
    title: string,
    protocol: "IMAP" | "SMTP",
    hostKey: "imapHost" | "smtpHost",
    portKey: "imapPort" | "smtpPort",
  ) => (
    <div className="server-block">
      <span className="field-label">{title}</span>
      <div className="server-row">
        <label className="field">
          <span className="sr-only">{protocol} server</span>
          <input
            value={form[hostKey]}
            onChange={(event) => updateForm({ [hostKey]: event.target.value })}
            placeholder={`${protocol.toLowerCase()}.example.com`}
            spellCheck={false}
            autoComplete="off"
          />
        </label>
        <label className="field field-port">
          <span className="sr-only">{protocol} port</span>
          <input
            type="number"
            min={1}
            max={65535}
            value={form[portKey]}
            onChange={(event) => updateForm({ [portKey]: event.target.value })}
          />
        </label>
      </div>
    </div>
  );

  return (
    <form className="account-fields" onSubmit={submit}>
      {gmail ? (
        <p className="connect-help">
          Google requires an app password here, not your normal password. Turn on 2-Step
          Verification, then{" "}
          <button
            type="button"
            className="text-button"
            onClick={() =>
              void api.openExternal(APP_PASSWORDS_URL).catch((error) =>
                setFormError(errorMessage(error)),
              )
            }
          >
            create an app password
          </button>
          .
        </p>
      ) : (
        <div className="preset-block">
          <span className="field-label">Quick setup</span>
          <div className="preset-row">
            {(
              [
                ["fastmail", "Fastmail"],
                ["icloud", "iCloud"],
                ["custom", "Other"],
              ] as [PresetId, string][]
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                className={`preset-chip ${preset === id ? "is-active" : ""}`}
                aria-pressed={preset === id}
                onClick={() => choosePreset(id)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
      )}

      <div className="form-grid">
        <label className="field">
          <span className="field-label">Account name</span>
          <input
            value={form.label}
            onChange={(event) => updateForm({ label: event.target.value })}
            placeholder="Work"
            autoComplete="off"
          />
        </label>
        <label className="field">
          <span className="field-label">Your name</span>
          <input
            value={form.ownerName}
            onChange={(event) => updateForm({ ownerName: event.target.value })}
            autoComplete="name"
          />
        </label>
        <label className="field span-2">
          <span className="field-label">Email address</span>
          <input
            type="email"
            value={form.email}
            onChange={(event) => updateForm({ email: event.target.value })}
            placeholder={gmail ? "you@gmail.com" : "you@example.com"}
            autoComplete="email"
          />
        </label>
        {!gmail && (
          <label className="field">
            <span className="field-label">Username</span>
            <input
              value={form.username}
              onChange={(event) => updateForm({ username: event.target.value })}
              placeholder="Same as email"
              autoComplete="username"
              spellCheck={false}
            />
          </label>
        )}
        <label className={`field ${gmail ? "span-2" : ""}`}>
          <span className="field-label">App password</span>
          <span className="field-password">
            <input
              type={showPassword ? "text" : "password"}
              value={form.password}
              onChange={(event) => updateForm({ password: event.target.value })}
              autoComplete="new-password"
            />
            <button
              type="button"
              className="field-reveal"
              onClick={() => setShowPassword((show) => !show)}
              aria-label={showPassword ? "Hide password" : "Show password"}
            >
              {showPassword ? <EyeSlash size={16} /> : <Eye size={16} />}
            </button>
          </span>
        </label>
      </div>

      {!gmail && (
        <>
          {serverRow("Incoming mail · IMAP over TLS", "IMAP", "imapHost", "imapPort")}
          {serverRow("Outgoing mail · SMTP over TLS or STARTTLS", "SMTP", "smtpHost", "smtpPort")}
        </>
      )}

      {formError && (
        <div className="form-error" role="alert">
          {formError}
        </div>
      )}

      <div className="add-account-actions">
        <button type="submit" className="btn-primary" disabled={submitting}>
          {submitting ? (
            <CircleNotch size={16} className="is-spinning" />
          ) : (
            <ShieldCheck size={16} />
          )}
          {submitting ? "Testing sign-in..." : "Test & add account"}
        </button>
        <span className="add-account-note">Nothing is saved until the sign-in succeeds.</span>
      </div>
    </form>
  );
}
