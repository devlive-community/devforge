import { Home } from "../../components/home";
import { pageMetadata } from "../../lib/metadata";

export const metadata = pageMetadata("zh-CN", "DevForge 文档");

export default function Page() {
  return <Home locale="zh-CN" />;
}
