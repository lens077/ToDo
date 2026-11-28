/**
 * Runtime platform probes shared by the Tauri shell.
 *
 * The app ships the same React bundle to macOS/Windows/Linux and Android; mobile
 * branches are limited to the places where the native capabilities differ
 * (directory pickers, export targets, opening exported files). Browser/mock
 * builds never report Android.
 */
export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/** Android WebView always includes `Android` in the user agent. */
export function isAndroidRuntime(): boolean {
  return isTauriRuntime() && /android/i.test(navigator.userAgent);
}
