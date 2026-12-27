import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { toAssetUrl } from './paths';

/**
 * Whether a cover is a screenshot from a save. Copying from Spark makes one for a title that has no
 * cover, named `covers/<UUID>.png` in VNCove’s own data. Covers from VNDB are JPEG files there.
 */
export function isSaveScreenshot(cover: string | null | undefined): boolean {
  return /[\\/]covers[\\/][0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}\.png$/i.test(cover ?? '');
}

/** The address of a cover to show, or null where the spoiler settings hide it. */
export function useCoverUrl() {
  const covers = useUiPrefsStore((s) => s.spoilerAccess.covers === true);
  const saves = useUiPrefsStore((s) => s.spoilerAccess.saves === true);
  return (cover: string | null | undefined) =>
    covers && (saves || !isSaveScreenshot(cover)) ? toAssetUrl(cover) : null;
}
