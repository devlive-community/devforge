# DevForge documentation

Use the workspace’s Node.js and pnpm versions.

```bash
pnpm install --frozen-lockfile
pnpm --filter @devforge/docs dev
pnpm --filter @devforge/docs build
```

Chinese and English articles live under `content/zh-CN` and `content/en`. Add matching article names to the two languages and register them in `lib/content.ts`. The bundled plugin catalog reads the desktop bundle list, plugin manifests, and translation files directly.

## GitHub Pages

`Documentation Pages` builds the static export in `docs/out` and deploys it from `dev`. The build checks internal links and exported assets. GitHub Pages supplies the base path to the build, so the same workflow serves the repository URL and the custom domain.

Set the Pages source to GitHub Actions. To use `devforge.devlive.org`, enter that custom domain in repository Pages settings and create a DNS CNAME named `devforge` in the `devlive.org` zone pointing to `devlive-community.github.io.` Once GitHub verifies DNS and issues a certificate, enforce HTTPS. [GitHub Pages custom-domain setup](https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/managing-a-custom-domain-for-your-github-pages-site)
