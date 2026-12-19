import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";
import sitemap from "@astrojs/sitemap";

const siteOrigin = "https://llonchj.github.io";
const basePath = "/spaserve";
const homeUrl = `${siteOrigin}${basePath}/`;
const ogImage = `${homeUrl}og-image.png`;
const ogImageAlt =
  "spaserve — the tiny, fast server for single-page applications";

const structuredData = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "WebSite",
      "@id": `${homeUrl}#website`,
      url: homeUrl,
      name: "spaserve",
      description:
        "A tiny, fast dedicated server for single-page applications that pairs with nginx, Caddy, Traefik or a CDN.",
      inLanguage: "en",
    },
    {
      "@type": "SoftwareApplication",
      "@id": `${homeUrl}#software`,
      name: "spaserve",
      applicationCategory: "DeveloperApplication",
      operatingSystem: "Linux, Docker",
      softwareRequirements: "Docker",
      description:
        "A tiny, fast server for single-page applications with built-in routing, caching, compression, runtime configuration and monitoring.",
      url: homeUrl,
      image: ogImage,
      codeRepository: "https://github.com/llonchj/spaserve",
      downloadUrl: "https://github.com/llonchj/spaserve/releases",
      license: "https://opensource.org/licenses/MIT",
      offers: {
        "@type": "Offer",
        price: "0",
        priceCurrency: "USD",
      },
    },
  ],
};

export default defineConfig({
  site: siteOrigin,
  base: basePath,
  integrations: [
    starlight({
      title: "spaserve",
      titleDelimiter: "—",
      description:
        "A tiny, fast dedicated server for single-page applications that fits behind nginx, Caddy, Traefik or a CDN: built-in routing, caching, compression, runtime configuration and monitoring.",
      head: [
        {
          tag: "meta",
          attrs: {
            name: "theme-color",
            content: "#050810",
            media: "(prefers-color-scheme: dark)",
          },
        },
        {
          tag: "meta",
          attrs: {
            name: "theme-color",
            content: "#f7faff",
            media: "(prefers-color-scheme: light)",
          },
        },
        {
          tag: "meta",
          attrs: {
            name: "keywords",
            content:
              "spaserve, SPA server, single-page application server, static server, Traefik, Caddy, nginx, AWS CloudFront, Cloudflare, Fastly, Azure Front Door, Google Cloud CDN, Docker static server",
          },
        },
        { tag: "meta", attrs: { property: "og:image", content: ogImage } },
        {
          tag: "meta",
          attrs: { property: "og:image:width", content: "1200" },
        },
        {
          tag: "meta",
          attrs: { property: "og:image:height", content: "630" },
        },
        {
          tag: "meta",
          attrs: { property: "og:image:alt", content: ogImageAlt },
        },
        { tag: "meta", attrs: { name: "twitter:image", content: ogImage } },
        {
          tag: "meta",
          attrs: { name: "twitter:image:alt", content: ogImageAlt },
        },
        {
          tag: "link",
          attrs: { rel: "manifest", href: `${basePath}/site.webmanifest` },
        },
        {
          tag: "script",
          attrs: { type: "application/ld+json" },
          content: JSON.stringify(structuredData),
        },
      ],
      social: [
        {
          icon: "github",
          label: "GitHub",
          href: "https://github.com/llonchj/spaserve",
        },
      ],
      editLink: {
        baseUrl: "https://github.com/llonchj/spaserve/edit/main/site/",
      },
      components: {
        Head: "./src/components/Head.astro",
        Header: "./src/components/Header.astro",
        ThemeSelect: "./src/components/ThemeSelect.astro",
        ThemeProvider: "./src/components/ThemeProvider.astro",
        Hero: "./src/components/Hero.astro",
      },
      customCss: ["./src/styles/custom.css"],
      sidebar: [
        {
          label: "Guide",
          items: [
            { label: "Getting started", slug: "getting-started" },
            { label: "Configuration", slug: "configuration" },
            { label: "In-memory cache", slug: "caching" },
            { label: "HTTP behavior", slug: "http-behavior" },
          ],
        },
        {
          label: "Operations",
          items: [
            { label: "Docker", slug: "docker" },
            { label: "Integrations", slug: "integrations" },
            { label: "Observability", slug: "observability" },
            { label: "Development", slug: "development" },
            { label: "Contributing", slug: "contributing" },
          ],
        },
      ],
    }),
    sitemap(),
  ],
});
