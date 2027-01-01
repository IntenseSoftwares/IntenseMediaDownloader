import type { AppSettings, CookieProfile } from './types';

export const CHROME_COOKIE_EXTENSION_URL =
  'https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc';

export const CHROME_ABE_BLOG_URL =
  'https://security.googleblog.com/2024/07/improving-security-of-chrome-cookies-on.html';

export const FIREFOX_PROFILES_HELP_URL =
  'https://support.mozilla.org/en-US/kb/profiles-where-firefox-stores-user-data';

export const INSTAGRAM_HOME_URL = 'https://www.instagram.com/';

/**
 * Pure helper ensuring YouTube cookie imports only ever update `active_cookie_profile_id`
 * and never disturb `active_social_cookie_profile_id`.
 */
export function applyYouTubeCookieProfileSelection(
  draft: AppSettings,
  profileId: string,
): AppSettings {
  return {
    ...draft,
    active_cookie_profile_id: profileId,
  };
}

/**
 * Pure helper ensuring Social Media cookie imports only ever update
 * `active_social_cookie_profile_id` and never modify `active_cookie_profile_id`.
 */
export function applySocialCookieProfileSelection(
  draft: AppSettings,
  profileId: string,
): AppSettings {
  return {
    ...draft,
    active_social_cookie_profile_id: profileId,
  };
}

/**
 * Pure helper clearing any removed profile ID from both YouTube and Social slots safely.
 */
export function clearRemovedCookieProfile(
  draft: AppSettings,
  removedProfileId: string,
): AppSettings {
  return {
    ...draft,
    active_cookie_profile_id:
      draft.active_cookie_profile_id === removedProfileId ? null : draft.active_cookie_profile_id,
    active_social_cookie_profile_id:
      draft.active_social_cookie_profile_id === removedProfileId
        ? null
        : draft.active_social_cookie_profile_id,
  };
}

export function isSocialCookieProfile(profile: CookieProfile): boolean {
  const SOCIAL_DOMAINS = [
    'instagram.com',
    'cdninstagram.com',
    'threads.net',
    'threads.com',
    'facebook.com',
    'fb.com',
    'fb.watch',
    'fbcdn.net',
    'meta.com',
    'x.com',
    'twitter.com',
    'twimg.com',
  ];
  return (
    profile.provider_scope === 'social_session' ||
    profile.domains.some((d) => {
      const low = d.toLowerCase();
      return SOCIAL_DOMAINS.some((sd) => low === sd || low.endsWith(`.${sd}`));
    })
  );
}

export function isXCookieProfile(profile: CookieProfile): boolean {
  const X_DOMAINS = ['x.com', 'twitter.com'];
  return profile.domains.some((d) => {
    const low = d.toLowerCase().replace(/^\./, '');
    return X_DOMAINS.some((xd) => low === xd || low.endsWith(`.${xd}`));
  });
}
