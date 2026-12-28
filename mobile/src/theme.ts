/**
 * Codex / ChatGPT Minimal Neutral Light & Dark palette matching `crates/akmux-desktop/src/theme.rs`.
 */

export interface MobileNeutralPalette {
  isDark: boolean;
  canvasBg: string;
  surfaceBg: string;
  cardBg: string;
  border: string;
  textPrimary: string;
  textSecondary: string;
  primaryBtnBg: string;
  primaryBtnFg: string;
  statusOk: string;
  statusWarn: string;
  statusError: string;
  diffAddBg: string;
  diffDelBg: string;
}

export const LIGHT_PALETTE: MobileNeutralPalette = {
  isDark: false,
  canvasBg: "#FFFFFF",
  surfaceBg: "#F9F9F9",
  cardBg: "#F4F4F4",
  border: "#E5E5E5",
  textPrimary: "#0D0D0D",
  textSecondary: "#6E6E80",
  primaryBtnBg: "#0D0D0D",
  primaryBtnFg: "#FFFFFF",
  statusOk: "#10A37F",
  statusWarn: "#D97706",
  statusError: "#DC2626",
  diffAddBg: "#ECFDF5",
  diffDelBg: "#FEF2F2",
};

export const DARK_PALETTE: MobileNeutralPalette = {
  isDark: true,
  canvasBg: "#212121",
  surfaceBg: "#171717",
  cardBg: "#2F2F2F",
  border: "#3A3A3A",
  textPrimary: "#ECECEC",
  textSecondary: "#9B9B9B",
  primaryBtnBg: "#ECECEC",
  primaryBtnFg: "#0D0D0D",
  statusOk: "#10A37F",
  statusWarn: "#F59E0B",
  statusError: "#F87171",
  diffAddBg: "#122B22",
  diffDelBg: "#31181A",
};

export function getNeutralPalette(scheme: "light" | "dark" | null | undefined): MobileNeutralPalette {
  return scheme === "dark" ? DARK_PALETTE : LIGHT_PALETTE;
}
