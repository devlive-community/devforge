import type { ReactNode } from "react";
import { sharedMetadata } from "../../lib/metadata";
import "../globals.css";

export const metadata = sharedMetadata;

export default function Layout({ children }: { children: ReactNode }) {
  return <html lang="zh-CN"><body>{children}</body></html>;
}
