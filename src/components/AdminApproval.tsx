import { Check, Copy } from "@phosphor-icons/react";
import { useState } from "react";

function approvalMessage(link: string): string {
  const id = new URL(link).searchParams.get("client_id");
  return `Hello,

Could you approve the mail app Windhover for our organization? It is an open-source Windows app in early preview, and Microsoft has not verified its publisher.

- Access: it can read, change and send mail, only as the person who signs in (IMAP.AccessAsUser.All and SMTP.Send, both delegated).
- Data: mail is stored unencrypted on that person's computer. It does not go to the developer.
- Application ID: ${id}
- Source code and privacy: https://github.com/damruravihara/windhover

This link opens the approval page:
${link}

After you accept, the browser will probably say it cannot open the page. That is expected. The approval worked if the address contains admin_consent=True.

The mailbox also needs IMAP and authenticated SMTP turned on in Exchange.`;
}

/** Help for people whose organization does not let them approve apps. */
export function AdminApproval({ link }: { link: string }) {
  const [copied, setCopied] = useState<"message" | "link" | null>(null);
  const [failed, setFailed] = useState(false);
  const message = approvalMessage(link);

  const copy = async (what: "message" | "link") => {
    setCopied(null);
    try {
      await navigator.clipboard.writeText(what === "link" ? link : message);
      setFailed(false);
      setCopied(what);
    } catch {
      setFailed(true);
    }
  };

  return (
    <details className="admin-approval">
      <summary>Does Microsoft say "Need admin approval"?</summary>
      <p>
        Your organization has to approve Windhover before you can use it. An administrator
        does this once, for everyone there. Send them this message, then sign in again after
        they accept.
      </p>
      <div className="admin-approval-actions">
        <button type="button" className="btn-secondary" onClick={() => void copy("message")}>
          {copied === "message" ? <Check size={15} /> : <Copy size={15} />}
          Copy message
        </button>
        <button type="button" className="text-button" onClick={() => void copy("link")}>
          Copy only the link
        </button>
        <span role="status">
          {copied === "message" && "Message copied."}
          {copied === "link" && "Link copied."}
        </span>
      </div>
      {failed && (
        <label className="field">
          <span className="field-label">Copying did not work. Select and copy this text:</span>
          <textarea readOnly rows={6} value={message} onFocus={(event) => event.target.select()} />
        </label>
      )}
    </details>
  );
}
