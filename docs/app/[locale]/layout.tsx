import type { ReactNode } from "react";
import { requireLocale, sharedMetadata } from "../../lib/metadata";
import { locales } from "../../lib/site";
import "../globals.css";

export const metadata = sharedMetadata;
export const dynamicParams = false;
export function generateStaticParams() {
  return locales.map((locale) => ({ locale }));
}

export default async function Layout({ children, params }: { children: ReactNode; params: Promise<{ locale: string }> }) {
  return <html lang={requireLocale((await params).locale)}><body>{children}</body></html>;
}
