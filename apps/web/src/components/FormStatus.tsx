import { createSignal, Show } from "solid-js";
import { errorText } from "../lib/errors";

/** A form's outcome: what went wrong (announced at once) or what was done. */
export function FormStatus(props: { ok?: string | undefined; error?: string | undefined }) {
  return (
    <>
      <Show when={props.ok}>
        <p class="form-ok" role="status">
          {props.ok}
        </p>
      </Show>
      <Show when={props.error}>
        <p class="form-error" role="alert">
          {props.error}
        </p>
      </Show>
    </>
  );
}

/** State for a form that reports its outcome with [`FormStatus`]. */
export function useFormStatus() {
  const [ok, setOk] = createSignal<string>();
  const [error, setError] = createSignal<string>();
  const run = async (work: () => Promise<unknown>, done: string) => {
    setOk(undefined);
    setError(undefined);
    try {
      await work();
      // No message of its own: keep what the work reported (succeed()).
      if (done) setOk(done);
      return true;
    } catch (e) {
      setError(errorText(e));
      return false;
    }
  };
  const fail = (message: string) => {
    setOk(undefined);
    setError(message);
  };
  const succeed = (message: string) => {
    setError(undefined);
    setOk(message);
  };
  return { ok, error, run, fail, succeed };
}
