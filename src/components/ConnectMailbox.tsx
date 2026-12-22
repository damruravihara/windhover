import { EnvelopeSimple, GoogleLogo, MicrosoftOutlookLogo } from "@phosphor-icons/react";
import { useState, type ReactNode } from "react";
import type { Account } from "../types";
import { AccountForm } from "./AccountForm";
import { MicrosoftSignIn } from "./MicrosoftSignIn";

type Provider = "microsoft" | "gmail" | "imap";

const PROVIDERS: { id: Provider; name: string; detail: string; icon: ReactNode }[] = [
  {
    id: "microsoft",
    name: "Outlook / Microsoft 365",
    detail: "Sign in with Microsoft",
    icon: <MicrosoftOutlookLogo size={20} />,
  },
  { id: "gmail", name: "Gmail", detail: "App password", icon: <GoogleLogo size={20} /> },
  {
    id: "imap",
    name: "Other mail server",
    detail: "IMAP and SMTP",
    icon: <EnvelopeSimple size={20} />,
  },
];

export function ConnectMailbox({ onAdded }: { onAdded: (account: Account) => void }) {
  const [provider, setProvider] = useState<Provider | null>(null);

  return (
    <div className="connect-mailbox">
      <div className="provider-list" role="group" aria-label="Mail provider">
        {PROVIDERS.map((entry) => (
          <button
            key={entry.id}
            type="button"
            className={`provider-option ${provider === entry.id ? "is-active" : ""}`}
            aria-pressed={provider === entry.id}
            data-provider={entry.id}
            onClick={() => setProvider(entry.id)}
          >
            <span aria-hidden="true">{entry.icon}</span>
            <span className="provider-copy">
              <strong>{entry.name}</strong>
              <span>{entry.detail}</span>
            </span>
          </button>
        ))}
      </div>
      {provider === "microsoft" && <MicrosoftSignIn onAdded={onAdded} />}
      {provider === "gmail" && <AccountForm key="gmail" kind="gmail" onAdded={onAdded} />}
      {provider === "imap" && <AccountForm key="imap" kind="imap" onAdded={onAdded} />}
    </div>
  );
}
