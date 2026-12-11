// Settings: Kite API credentials (the secret is write-only), redirect URL,
// login and logout, the paste-redirect fallback, the session card, and the
// paper account capital with Reset.

import { zodResolver } from "@hookform/resolvers/zod";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useForm } from "react-hook-form";
import { z } from "zod";

import { PaperAccountCard } from "@/components/books/FundsPanel";
import { Chip, type ChipTone } from "@/components/common/Chip";
import { Num } from "@/components/common/Num";
import { ConfirmDialog, SummaryList } from "@/components/orders/ConfirmDialog";
import { ThirdPartyLicenses } from "@/components/settings/ThirdPartyLicenses";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { PAPER_ACCOUNT_KEY } from "@/lib/events";
import { formatDateTimeIst, formatPaise, paiseToInput, parseRupeesToPaise } from "@/lib/format";
import {
  cancelLogin,
  completeLoginFromUrl,
  getBrokerConfig,
  getPaperAccount,
  logout,
  resetPaperAccount,
  saveBrokerConfig,
  startLogin,
  toAppError,
} from "@/lib/ipc";
import { queryClient } from "@/lib/queryClient";
import type { SaveBrokerConfigArgs, SessionView } from "@/lib/types";
import { useApp } from "@/stores/app";
import { bookKey } from "@/stores/books";
import { toast, toastError } from "@/stores/toasts";
import { PageFrame } from "./BookPage";

export const REDIRECT_HELP = "This must exactly match the redirect URL registered on the Kite developer console.";
const FALLBACK_DEFAULT_REDIRECT = "http://127.0.0.1:5000/zerodha/callback";
// eslint-disable-next-line no-control-regex
const BAD_CHARS = /[\s\u0000-\u001f\u007f]/;

function Section({ title, children, aside }: { title: string; children: ReactNode; aside?: ReactNode }) {
  return (
    <section className="flex flex-col gap-3 rounded-lg border bg-card px-4 py-4">
      <div className="flex items-center gap-2">
        <h2 className="text-base font-semibold">{title}</h2>
        <div className="ml-auto">{aside}</div>
      </div>
      {children}
    </section>
  );
}

// ---------------------------------------------------------------------------
// Broker credentials
// ---------------------------------------------------------------------------

interface CredValues {
  apiKey: string;
  apiSecret: string;
  redirectUrl: string;
}

function credSchema(keySet: boolean, secretSet: boolean) {
  return z.object({
    apiKey: z
      .string()
      .transform((s) => s.trim())
      .refine((s) => s.length > 0 || keySet, "Enter the API key from the Kite developer console.")
      .refine((s) => !BAD_CHARS.test(s), "The API key cannot contain spaces or control characters."),
    apiSecret: z
      .string()
      .refine((s) => s.trim().length > 0 || secretSet, "Enter the API secret from the Kite developer console.")
      .refine((s) => !BAD_CHARS.test(s.trim()), "The API secret cannot contain spaces or control characters."),
    redirectUrl: z
      .string()
      .transform((s) => s.trim())
      .refine((s) => {
        try {
          const u = new URL(s);
          return u.protocol === "http:" || u.protocol === "https:";
        } catch {
          return false;
        }
      }, "Enter a full http or https address."),
  });
}

function CredentialsCard({ session }: { session: SessionView }) {
  const config = useApp((s) => s.brokerConfig);
  const setConfig = useApp((s) => s.setBrokerConfig);
  const [replaceSecret, setReplaceSecret] = useState(false);
  const [saving, setSaving] = useState(false);
  const [confirmArgs, setConfirmArgs] = useState<SaveBrokerConfigArgs | null>(null);

  const keySet = config?.apiKeySet ?? false;
  const secretSet = config?.apiSecretSet ?? false;
  const defaultRedirect = config?.defaultRedirectUrl ?? FALLBACK_DEFAULT_REDIRECT;

  // One-shot read when the page opens, so the card shows the saved values.
  useEffect(() => {
    getBrokerConfig()
      .then(setConfig)
      .catch(() => undefined);
  }, [setConfig]);

  const form = useForm<CredValues, unknown, CredValues>({
    resolver: zodResolver(credSchema(keySet, secretSet)),
    defaultValues: { apiKey: "", apiSecret: "", redirectUrl: config?.redirectUrl ?? defaultRedirect },
  });
  const { register, handleSubmit, formState, setValue, reset, getValues } = form;

  // Show a newly read saved redirect URL, but never wipe what the user is
  // typing: reset only when the saved value changed and the form is untouched
  // (no key or secret typed, redirect URL still the previously saved one).
  const savedRedirect = config ? config.redirectUrl || config.defaultRedirectUrl : undefined;
  const lastSaved = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (savedRedirect === undefined || savedRedirect === lastSaved.current) return;
    const v = getValues();
    const untouched = !v.apiKey && !v.apiSecret && (lastSaved.current === undefined || v.redirectUrl === lastSaved.current);
    lastSaved.current = savedRedirect;
    if (untouched) reset({ apiKey: "", apiSecret: "", redirectUrl: savedRedirect });
  }, [savedRedirect, getValues, reset]);

  async function save(args: SaveBrokerConfigArgs) {
    setSaving(true);
    try {
      const view = await saveBrokerConfig(args);
      setConfig(view);
      setReplaceSecret(false);
      lastSaved.current = view.redirectUrl || view.defaultRedirectUrl;
      reset({ apiKey: "", apiSecret: "", redirectUrl: lastSaved.current });
      toast("success", "Kite settings saved", view.apiSecretSet ? "API secret: set." : "API secret: not set.");
    } catch (err) {
      const e = toAppError(err);
      // The backend asks for confirmation when the saved credentials would end
      // a session the UI did not know about yet: ask the user, then resend.
      if (e.kind === "validation" && e.detail === "confirmEndSession" && !args.confirmEndSession) {
        setSaving(false);
        setConfirmArgs({ ...args, confirmEndSession: true });
        return;
      }
      toastError("Kite settings were not saved", e);
    }
    setSaving(false);
    setConfirmArgs(null);
  }

  const onSubmit = handleSubmit((v) => {
    const args: SaveBrokerConfigArgs = { redirectUrl: v.redirectUrl };
    if (v.apiKey) args.apiKey = v.apiKey;
    if (v.apiSecret.trim()) args.apiSecret = v.apiSecret.trim();
    const changesCreds = args.apiKey !== undefined || args.apiSecret !== undefined;
    const live = session.state === "active" || session.state === "unverified";
    if (changesCreds && live) {
      setConfirmArgs({ ...args, confirmEndSession: true });
      return;
    }
    void save(args);
  });

  const errors = formState.errors;
  return (
    <Section title="Kite API">
      <form className="flex flex-col gap-4" onSubmit={onSubmit} noValidate>
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="api-key">API key</Label>
          {keySet && (
            <p className="text-xs text-muted-foreground">
              Saved key: <span className="font-mono">{config?.apiKeyMasked ?? "set"}</span>. Leave blank to keep it.
            </p>
          )}
          <Input id="api-key" autoComplete="off" spellCheck={false} placeholder={keySet ? "Enter a new key to replace it" : "API key"} aria-invalid={!!errors.apiKey} aria-describedby={errors.apiKey ? "api-key-error" : undefined} {...register("apiKey")} />
          {errors.apiKey && <p id="api-key-error" className="text-xs text-loss">{errors.apiKey.message}</p>}
        </div>

        <div className="flex flex-col gap-1.5">
          {/* The label names the input only while the input is shown. */}
          {!secretSet || replaceSecret ? (
            <Label htmlFor="api-secret">API secret</Label>
          ) : (
            <span className="text-sm font-medium">API secret</span>
          )}
          <div className="flex items-center gap-2">
            <Chip tone={secretSet ? "success" : "muted"} dot>
              API secret: {secretSet ? "set" : "not set"}
            </Chip>
            {secretSet && !replaceSecret && (
              <Button type="button" size="sm" variant="outline" onClick={() => setReplaceSecret(true)}>
                Replace
              </Button>
            )}
            {secretSet && replaceSecret && (
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => {
                  setReplaceSecret(false);
                  setValue("apiSecret", "");
                }}
              >
                Keep saved secret
              </Button>
            )}
          </div>
          {(!secretSet || replaceSecret) && (
            <Input
              id="api-secret"
              type="password"
              autoComplete="new-password"
              spellCheck={false}
              placeholder={secretSet ? "New API secret (blank keeps the saved one)" : "API secret"}
              aria-invalid={!!errors.apiSecret} aria-describedby={errors.apiSecret ? "api-secret-error" : undefined}
              {...register("apiSecret")}
            />
          )}
          <p className="text-xs text-muted-foreground">
            The secret is stored in the system credential store (Windows Credential Manager, macOS Keychain or the Linux keyring). It is never shown again or sent to this window.
          </p>
          {errors.apiSecret && <p id="api-secret-error" className="text-xs text-loss">{errors.apiSecret.message}</p>}
        </div>

        <div className="flex flex-col gap-1.5">
          <Label htmlFor="redirect-url">Redirect URL</Label>
          <div className="flex gap-2">
            <Input id="redirect-url" spellCheck={false} aria-invalid={!!errors.redirectUrl} aria-describedby={errors.redirectUrl ? "redirect-url-error" : undefined} {...register("redirectUrl")} />
            <Button type="button" variant="outline" onClick={() => setValue("redirectUrl", defaultRedirect, { shouldDirty: true })}>
              Use default
            </Button>
          </div>
          <p className="text-xs text-muted-foreground">
            {REDIRECT_HELP} Default: <span className="font-mono">{defaultRedirect}</span>
          </p>
          {errors.redirectUrl && <p id="redirect-url-error" className="text-xs text-loss">{errors.redirectUrl.message}</p>}
        </div>

        <div>
          <Button type="submit" disabled={saving}>
            {saving ? "Saving" : "Save"}
          </Button>
        </div>
      </form>

      <ConfirmDialog
        open={confirmArgs !== null}
        onOpenChange={(o) => !o && setConfirmArgs(null)}
        title="End the Kite session?"
        tone="danger"
        description="Changing the API key or secret ends the current Kite session. You will need to log in again."
        confirmLabel="Save and end session"
        busyLabel="Saving"
        busy={saving}
        onConfirm={() => confirmArgs && void save(confirmArgs)}
      />
    </Section>
  );
}

// ---------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------

const SESSION_LABEL: Record<SessionView["state"], { text: string; tone: ChipTone }> = {
  loggedOut: { text: "Not logged in", tone: "muted" },
  loggingIn: { text: "Logging in", tone: "info" },
  exchanging: { text: "Completing login", tone: "info" },
  unverified: { text: "Not checked yet", tone: "warning" },
  active: { text: "Active", tone: "success" },
  expired: { text: "Expired", tone: "danger" },
};

function SessionCard({ session }: { session: SessionView }) {
  const config = useApp((s) => s.brokerConfig);
  const setSession = useApp((s) => s.setSession);
  const [busy, setBusy] = useState<string | null>(null);
  const [pasted, setPasted] = useState("");
  const label = SESSION_LABEL[session.state];
  const credsReady = !!config?.apiKeySet && !!config?.apiSecretSet;
  const inFlow = session.state === "loggingIn" || session.state === "exchanging";
  const hasSession = session.state === "active" || session.state === "unverified";

  async function run(name: string, fn: () => Promise<unknown>, failTitle: string) {
    setBusy(name);
    try {
      await fn();
    } catch (err) {
      toastError(failTitle, toAppError(err));
    } finally {
      setBusy(null);
    }
  }

  return (
    <Section
      title="Kite session"
      aside={
        <Chip tone={label.tone} dot>
          {label.text}
        </Chip>
      }
    >
      {session.message && <p className="rounded-md border border-l-4 border-l-warning px-3 py-2 text-sm">{session.message}</p>}
      {hasSession || session.userId ? (
        <SummaryList
          rows={[
            ["User id", session.userId ?? "--"],
            ["Name", session.userName ?? "--"],
            ["Email", session.email ?? "--"],
            ["Broker", session.broker ?? "--"],
            ["Exchanges", session.exchanges.length ? session.exchanges.join(", ") : "--"],
            ["Products", session.products.length ? session.products.join(", ") : "--"],
            ["Order types", session.orderTypes.length ? session.orderTypes.join(", ") : "--"],
            ["Login time (IST)", session.loginTime ?? "--"],
            ["Expires (IST)", <Num key="exp" text={formatDateTimeIst(session.expiresAtMs)} />],
          ]}
        />
      ) : (
        <p className="text-sm text-muted-foreground">
          {credsReady
            ? "Press Login with Kite to open the Kite login window."
            : "Save the API key and API secret first, then log in."}
        </p>
      )}

      <div className="flex flex-wrap gap-2">
        <Button
          disabled={!credsReady || inFlow || busy !== null}
          onClick={() => void run("login", () => startLogin(), "The Kite login did not start")}
        >
          {busy === "login" ? "Opening" : "Login with Kite"}
        </Button>
        {session.state === "loggingIn" && (
          <Button
            variant="outline"
            disabled={busy !== null}
            onClick={() => void run("cancel", async () => setSession(await cancelLogin()), "The login was not cancelled")}
          >
            Cancel login
          </Button>
        )}
        {hasSession && (
          <Button
            variant="outline"
            disabled={busy !== null}
            onClick={() =>
              void run(
                "logout",
                async () => {
                  setSession(await logout());
                  toast("info", "Logged out", "The local session is cleared and the feed is stopped.");
                },
                "Logout failed",
              )
            }
          >
            {busy === "logout" ? "Logging out" : "Logout"}
          </Button>
        )}
      </div>

      <div className="flex flex-col gap-1.5 border-t pt-3">
        <Label htmlFor="paste-url">Paste the redirected URL</Label>
        <p className="text-xs text-muted-foreground">
          If the login window does not return to the app, copy the full address it ended on and paste it here.
        </p>
        <div className="flex gap-2">
          <Input
            id="paste-url"
            spellCheck={false}
            value={pasted}
            placeholder="http://127.0.0.1:5000/zerodha/callback?..."
            onChange={(e) => setPasted(e.target.value)}
          />
          <Button
            variant="outline"
            disabled={!pasted.trim() || busy !== null}
            onClick={() =>
              void run(
                "paste",
                async () => {
                  setSession(await completeLoginFromUrl(pasted.trim()));
                  setPasted("");
                },
                "The login was not completed",
              )
            }
          >
            {busy === "paste" ? "Completing" : "Complete login"}
          </Button>
        </div>
      </div>
    </Section>
  );
}

// ---------------------------------------------------------------------------
// Paper account
// ---------------------------------------------------------------------------

function PaperCard() {
  const account = useQuery({ queryKey: PAPER_ACCOUNT_KEY, queryFn: getPaperAccount });
  const [capital, setCapital] = useState("");
  const [confirming, setConfirming] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (account.data && capital === "") setCapital(paiseToInput(account.data.capitalPaise));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [account.data]);

  const parsed = parseRupeesToPaise(capital);
  const capitalError = capital.trim() === "" ? undefined : parsed === null || parsed <= 0 ? "Enter a capital above zero in rupees." : undefined;

  async function reset(paise: number) {
    setBusy(true);
    try {
      const view = await resetPaperAccount(paise);
      queryClient.setQueryData(PAPER_ACCOUNT_KEY, view);
      for (const v of ["funds", "orders", "trades", "positions", "holdings"] as const) {
        void queryClient.invalidateQueries({ queryKey: bookKey("paper", v) });
      }
      toast("success", "Paper account reset", `New capital ${formatPaise(view.capitalPaise)}.`);
    } catch (err) {
      toastError("The paper account was not reset", toAppError(err));
    } finally {
      setBusy(false);
      setConfirming(null);
    }
  }

  return (
    <Section title="Paper account">
      {account.isError ? (
        <p className="text-sm text-muted-foreground">The paper account could not be read: {toAppError(account.error).message}</p>
      ) : (
        <PaperAccountCard account={account.data} />
      )}
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="paper-capital">Capital (Rs)</Label>
        <div className="flex gap-2">
          <Input
            id="paper-capital"
            inputMode="decimal"
            className="max-w-60 text-right tabular-nums"
            value={capital}
            aria-invalid={!!capitalError} aria-describedby={capitalError ? "paper-capital-error" : undefined}
            onChange={(e) => setCapital(e.target.value)}
          />
          <Button
            variant="destructive"
            disabled={busy || parsed === null || parsed <= 0}
            onClick={() => parsed !== null && setConfirming(parsed)}
          >
            Reset paper account
          </Button>
        </div>
        {capitalError && <p id="paper-capital-error" className="text-xs text-loss">{capitalError}</p>}
        <p className="text-xs text-muted-foreground">
          Reset starts a new paper account with this capital. Earlier paper orders, trades, positions and holdings no longer show.
        </p>
      </div>
      <ConfirmDialog
        open={confirming !== null}
        onOpenChange={(o) => !o && setConfirming(null)}
        title="Reset the paper account?"
        tone="danger"
        description="PAPER: this clears paper orders, trades, positions and holdings from view and starts a new account. Nothing is sent to Zerodha."
        confirmLabel="Reset"
        busyLabel="Resetting"
        busy={busy}
        onConfirm={() => confirming !== null && void reset(confirming)}
      >
        {confirming !== null && <SummaryList rows={[["New capital (Rs)", formatPaise(confirming)]]} />}
      </ConfirmDialog>
    </Section>
  );
}

export function SettingsPage() {
  const session = useApp((s) => s.session);
  return (
    <PageFrame>
      <h1 className="text-lg font-semibold">Settings</h1>
      <div className="grid gap-4 xl:grid-cols-2">
        <div className="flex flex-col gap-4">
          <CredentialsCard session={session} />
          <SessionCard session={session} />
        </div>
        <PaperCard />
      </div>
      <Section title="Third-party licenses">
        <ThirdPartyLicenses />
      </Section>
    </PageFrame>
  );
}
