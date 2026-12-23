import { CircleNotch, MicrosoftOutlookLogo } from "@phosphor-icons/react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { api, errorMessage } from "../lib/api";
import type { Account } from "../types";
import { AdminApproval } from "./AdminApproval";

const CLIENT_ID_KEY = "windhover.msClientId";

function readClientId(): string {
  try {
    return window.localStorage.getItem(CLIENT_ID_KEY) ?? "";
  } catch {
    return "";
  }
}

/** The approval link for the registration in use. */
function approvalLink(link: string, clientId: string): string {
  if (!clientId) return link;
  const url = new URL(link);
  url.searchParams.set("client_id", clientId);
  return url.href;
}

export function MicrosoftSignIn({ onAdded }: { onAdded: (account: Account) => void }) {
  const [builtIn, setBuiltIn] = useState<boolean | null>(null);
  const [approvalUrl, setApprovalUrl] = useState("");
  // The registration last tried. Microsoft may refuse in the browser without
  // telling Windhover, so the help is offered from the first try on.
  const [tried, setTried] = useState<string | null>(null);
  const [clientId, setClientId] = useState(readClientId);
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const waitingRef = useRef(false);

  useEffect(() => {
    api
      .microsoftConfig()
      .then((config) => {
        setBuiltIn(config.hasBuiltInClientId);
        setApprovalUrl(config.approvalUrl);
      })
      .catch((reason) => setError(errorMessage(reason)));
    // Closing the panel abandons a sign-in that is still waiting.
    return () => {
      if (waitingRef.current) void api.cancelSignIn();
    };
  }, []);

  const signIn = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (waiting) return;
    const id = builtIn ? "" : clientId.trim();
    if (!builtIn && !id) {
      setError("Enter your Application (client) ID first.");
      return;
    }
    setError(null);
    setTried(id);
    setWaiting(true);
    waitingRef.current = true;
    try {
      const account = await api.signInMicrosoft(id);
      waitingRef.current = false;
      if (id) {
        try {
          window.localStorage.setItem(CLIENT_ID_KEY, id);
        } catch {
          // Only means typing it again next time.
        }
      }
      onAdded(account);
    } catch (reason) {
      waitingRef.current = false;
      setError(errorMessage(reason));
      setWaiting(false);
    }
  };

  return (
    <form className="account-fields" onSubmit={signIn}>
      <p className="connect-help">
        You sign in on Microsoft's own page in your browser. Windhover never sees your
        password.
      </p>
      {builtIn === false && (
        <>
          <label className="field">
            <span className="field-label">Application (client) ID</span>
            <input
              value={clientId}
              onChange={(event) => {
                setClientId(event.target.value);
                setError(null);
              }}
              placeholder="00000000-0000-0000-0000-000000000000"
              spellCheck={false}
              autoComplete="off"
            />
          </label>
          <p className="connect-help">
            Microsoft needs each mail app to be registered. In the Microsoft Entra admin
            center, add an app registration for work and personal accounts, add the
            "Mobile and desktop applications" platform with the redirect URI
            http://localhost, then paste its ID here.
          </p>
        </>
      )}

      {error && (
        <div className="form-error" role="alert">
          {error}
        </div>
      )}

      <div className="add-account-actions">
        <button type="submit" className="btn-primary" disabled={waiting || builtIn === null}>
          {waiting ? (
            <CircleNotch size={16} className="is-spinning" />
          ) : (
            <MicrosoftOutlookLogo size={16} />
          )}
          {waiting ? "Waiting for your browser..." : "Sign in with Microsoft"}
        </button>
        {waiting && (
          <button type="button" className="text-button" onClick={() => void api.cancelSignIn()}>
            Cancel
          </button>
        )}
      </div>

      {tried !== null && approvalUrl && (
        <AdminApproval link={approvalLink(approvalUrl, tried)} />
      )}
    </form>
  );
}
