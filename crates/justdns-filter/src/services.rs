// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The curated catalogue of blockable services.
//!
//! A "service" is a well-known product — a social network, a streaming or music
//! service, a messenger, a game store — bundled as the small set of domains it
//! relies on, so the whole thing can be blocked with a single switch instead of
//! hand-copying domains. This mirrors AdGuard Home's "Blocked Services".
//!
//! The catalogue is compiled in, so it works with no network access. Each service
//! becomes one block source in a resolved [`Policy`](crate::Policy): the domains
//! match exactly or by sub-domain
//! (see [`DomainSet`]), and the user's allow list still wins over them. A service
//! is referenced as a list object with the id `svc:<id>`, so it toggles through
//! the very same per-scope mechanism as every other list.

use crate::DomainSet;

/// The prefix that turns a catalogue service id (`tiktok`) into the list-object
/// id used across policies, deltas and the API (`svc:tiktok`).
pub const SERVICE_PREFIX: &str = "svc:";

/// One entry in the blockable-services catalogue: a product and the domains it
/// needs, grouped for the dashboard's category filter.
#[derive(Clone, Copy, Debug)]
pub struct Service {
    /// Stable machine id, e.g. `tiktok`. The list-object id is `svc:<id>`.
    pub id: &'static str,
    /// Display name shown in the dashboard and reported when a query is blocked.
    pub name: &'static str,
    /// Coarse grouping for the catalogue filter: one of `social`, `video`,
    /// `messaging`, `gaming` or `music`.
    pub category: &'static str,
    /// The domains this service relies on. Matched exactly or by sub-domain, so
    /// only the registrable roots are listed.
    pub domains: &'static [&'static str],
}

impl Service {
    /// The list-object id for this service (`svc:<id>`), as used in policies,
    /// deltas and the API.
    pub fn object_id(&self) -> String {
        format!("{SERVICE_PREFIX}{}", self.id)
    }

    /// Build the domain set this service blocks. Cheap — each catalogue entry is
    /// a handful of domains.
    pub fn domain_set(&self) -> DomainSet {
        let mut set = DomainSet::new();
        for domain in self.domains {
            set.add_rules(domain);
        }
        set
    }
}

/// The whole catalogue, grouped by category.
pub fn services() -> &'static [Service] {
    SERVICES
}

/// Look up a service by its machine id (the bare id, without the `svc:` prefix).
pub fn service(id: &str) -> Option<&'static Service> {
    SERVICES.iter().find(|service| service.id == id)
}

/// All known categories, in display order.
#[cfg(test)]
const CATEGORIES: &[&str] = &[
    "social", "video", "messaging", "gaming", "music", "streaming",
    "shopping", "news", "gambling", "dating", "vpn", "email",
    "productivity", "education", "crypto", "adult", "ki",
];

static SERVICES: &[Service] = &[
    // ═══════════════════════ Social ═══════════════════════
    Service { id: "facebook", name: "Facebook", category: "social", domains: &["facebook.com", "facebook.net", "fbcdn.net", "fbsbx.com", "fb.com", "fb.me"] },
    Service { id: "instagram", name: "Instagram", category: "social", domains: &["instagram.com", "cdninstagram.com", "ig.me"] },
    Service { id: "tiktok", name: "TikTok", category: "social", domains: &["tiktok.com", "tiktokcdn.com", "tiktokv.com", "byteoversea.com", "ibytedtos.com", "musical.ly"] },
    Service { id: "x", name: "X (Twitter)", category: "social", domains: &["twitter.com", "x.com", "t.co", "twimg.com"] },
    Service { id: "snapchat", name: "Snapchat", category: "social", domains: &["snapchat.com", "sc-cdn.net", "snap.com", "snapkit.co"] },
    Service { id: "reddit", name: "Reddit", category: "social", domains: &["reddit.com", "redd.it", "redditstatic.com", "redditmedia.com"] },
    Service { id: "pinterest", name: "Pinterest", category: "social", domains: &["pinterest.com", "pinimg.com"] },
    Service { id: "linkedin", name: "LinkedIn", category: "social", domains: &["linkedin.com", "licdn.com"] },
    Service { id: "threads", name: "Threads", category: "social", domains: &["threads.net"] },
    Service { id: "mastodon", name: "Mastodon", category: "social", domains: &["mastodon.social", "joinmastodon.org"] },
    Service { id: "bluesky", name: "Bluesky", category: "social", domains: &["bsky.app", "bsky.social"] },
    Service { id: "tumblr", name: "Tumblr", category: "social", domains: &["tumblr.com"] },
    Service { id: "quora", name: "Quora", category: "social", domains: &["quora.com", "quoracdn.net"] },
    Service { id: "vk", name: "VK", category: "social", domains: &["vk.com", "vkontakte.ru", "userapi.com", "vk.me"] },
    Service { id: "weibo", name: "Weibo", category: "social", domains: &["weibo.com", "weibo.cn", "sinaimg.cn"] },
    Service { id: "xing", name: "XING", category: "social", domains: &["xing.com"] },
    Service { id: "flickr", name: "Flickr", category: "social", domains: &["flickr.com", "staticflickr.com"] },
    Service { id: "truth-social", name: "Truth Social", category: "social", domains: &["truthsocial.com"] },
    // ═══════════════════════ Video ═══════════════════════
    Service { id: "youtube", name: "YouTube", category: "video", domains: &["youtube.com", "youtu.be", "ytimg.com", "youtube-nocookie.com", "googlevideo.com"] },
    Service { id: "netflix", name: "Netflix", category: "video", domains: &["netflix.com", "nflxvideo.net", "nflximg.net", "nflxext.com", "nflxso.net"] },
    Service { id: "twitch", name: "Twitch", category: "video", domains: &["twitch.tv", "ttvnw.net", "jtvnw.net", "twitchcdn.net"] },
    Service { id: "disneyplus", name: "Disney+", category: "video", domains: &["disneyplus.com", "disney-plus.net", "dssott.com", "bamgrid.com"] },
    Service { id: "primevideo", name: "Prime Video", category: "video", domains: &["primevideo.com", "aiv-cdn.net", "aiv-delivery.net"] },
    Service { id: "hbomax", name: "Max (HBO)", category: "video", domains: &["max.com", "hbomax.com", "hbonow.com", "hbogo.com"] },
    Service { id: "vimeo", name: "Vimeo", category: "video", domains: &["vimeo.com", "vimeocdn.com"] },
    Service { id: "dailymotion", name: "Dailymotion", category: "video", domains: &["dailymotion.com", "dm-event.net", "dmcdn.net"] },
    Service { id: "crunchyroll", name: "Crunchyroll", category: "video", domains: &["crunchyroll.com", "vrv.co"] },
    Service { id: "peacock", name: "Peacock", category: "video", domains: &["peacocktv.com"] },
    Service { id: "paramount", name: "Paramount+", category: "video", domains: &["paramountplus.com", "cbsi.com", "cbsistatic.com"] },
    Service { id: "bilibili", name: "Bilibili", category: "video", domains: &["bilibili.com", "bilivideo.com", "hdslb.com"] },
    Service { id: "rumble", name: "Rumble", category: "video", domains: &["rumble.com"] },
    Service { id: "odysee", name: "Odysee", category: "video", domains: &["odysee.com", "lbry.com"] },
    Service { id: "9gag", name: "9GAG", category: "video", domains: &["9gag.com", "9cache.com"] },
    // ═══════════════════════ Messaging ═══════════════════════
    Service { id: "whatsapp", name: "WhatsApp", category: "messaging", domains: &["whatsapp.com", "whatsapp.net", "wa.me"] },
    Service { id: "telegram", name: "Telegram", category: "messaging", domains: &["telegram.org", "telegram.me", "t.me", "telegra.ph", "tdesktop.com"] },
    Service { id: "discord", name: "Discord", category: "messaging", domains: &["discord.com", "discord.gg", "discordapp.com", "discordapp.net", "discord.media"] },
    Service { id: "signal", name: "Signal", category: "messaging", domains: &["signal.org", "signal.art"] },
    Service { id: "viber", name: "Viber", category: "messaging", domains: &["viber.com"] },
    Service { id: "wechat", name: "WeChat", category: "messaging", domains: &["wechat.com", "weixin.qq.com", "wx.qq.com"] },
    Service { id: "line", name: "LINE", category: "messaging", domains: &["line.me", "line-scdn.net", "line-apps.com"] },
    Service { id: "skype", name: "Skype", category: "messaging", domains: &["skype.com", "skypeassets.com"] },
    Service { id: "slack", name: "Slack", category: "messaging", domains: &["slack.com", "slack-edge.com", "slack-imgs.com", "slack-files.com"] },
    Service { id: "teams", name: "Microsoft Teams", category: "messaging", domains: &["teams.microsoft.com", "teams.live.com"] },
    Service { id: "zoom", name: "Zoom", category: "messaging", domains: &["zoom.us", "zoom.com", "zoomcdn.com"] },
    Service { id: "threema", name: "Threema", category: "messaging", domains: &["threema.ch"] },
    Service { id: "element", name: "Element (Matrix)", category: "messaging", domains: &["element.io", "matrix.org"] },
    Service { id: "kik", name: "Kik", category: "messaging", domains: &["kik.com"] },
    // ═══════════════════════ Gaming ═══════════════════════
    Service { id: "steam", name: "Steam", category: "gaming", domains: &["steampowered.com", "steamcommunity.com", "steamstatic.com", "steamcontent.com", "steamusercontent.com"] },
    Service { id: "epicgames", name: "Epic Games", category: "gaming", domains: &["epicgames.com", "unrealengine.com", "fortnite.com", "easyanticheat.net"] },
    Service { id: "roblox", name: "Roblox", category: "gaming", domains: &["roblox.com", "rbxcdn.com", "robloxlabs.com"] },
    Service { id: "ea", name: "EA", category: "gaming", domains: &["ea.com", "origin.com", "tnt-ea.com"] },
    Service { id: "riot", name: "Riot Games", category: "gaming", domains: &["riotgames.com", "leagueoflegends.com", "valorantesports.com"] },
    Service { id: "xbox", name: "Xbox Live", category: "gaming", domains: &["xbox.com", "xboxlive.com", "xboxservices.com"] },
    Service { id: "playstation", name: "PlayStation Network", category: "gaming", domains: &["playstation.com", "playstation.net", "sonyentertainmentnetwork.com"] },
    Service { id: "nintendo", name: "Nintendo", category: "gaming", domains: &["nintendo.com", "nintendo.net", "nso-app.com"] },
    Service { id: "blizzard", name: "Blizzard", category: "gaming", domains: &["blizzard.com", "battle.net", "blzstatic.cn"] },
    Service { id: "ubisoft", name: "Ubisoft", category: "gaming", domains: &["ubisoft.com", "ubi.com"] },
    Service { id: "gog", name: "GOG", category: "gaming", domains: &["gog.com", "gogalaxy.com"] },
    Service { id: "minecraft", name: "Minecraft", category: "gaming", domains: &["minecraft.net", "mojang.com"] },
    Service { id: "supercell", name: "Supercell", category: "gaming", domains: &["supercell.com", "brawlstars.com", "clashofclans.com"] },
    Service { id: "rockstar", name: "Rockstar Games", category: "gaming", domains: &["rockstargames.com", "socialclub.rockstargames.com"] },
    // ═══════════════════════ Music ═══════════════════════
    Service { id: "spotify", name: "Spotify", category: "music", domains: &["spotify.com", "scdn.co", "spotifycdn.com", "spoti.fi", "pscdn.co"] },
    Service { id: "apple-music", name: "Apple Music", category: "music", domains: &["music.apple.com", "itunes.apple.com"] },
    Service { id: "soundcloud", name: "SoundCloud", category: "music", domains: &["soundcloud.com", "sndcdn.com"] },
    Service { id: "deezer", name: "Deezer", category: "music", domains: &["deezer.com", "dzcdn.net"] },
    Service { id: "tidal", name: "TIDAL", category: "music", domains: &["tidal.com", "tidalhifi.com"] },
    Service { id: "pandora", name: "Pandora", category: "music", domains: &["pandora.com"] },
    Service { id: "amazon-music", name: "Amazon Music", category: "music", domains: &["music.amazon.com", "amazonmusic.com"] },
    Service { id: "youtube-music", name: "YouTube Music", category: "music", domains: &["music.youtube.com"] },
    // ═══════════════════════ Streaming (Audio/Live) ═══════════════════════
    Service { id: "kick", name: "Kick", category: "streaming", domains: &["kick.com"] },
    Service { id: "mixcloud", name: "Mixcloud", category: "streaming", domains: &["mixcloud.com"] },
    Service { id: "clubhouse", name: "Clubhouse", category: "streaming", domains: &["clubhouseapi.com", "joinclubhouse.com"] },
    // ═══════════════════════ Shopping ═══════════════════════
    Service { id: "amazon", name: "Amazon", category: "shopping", domains: &["amazon.com", "amazon.de", "amazon.co.uk", "amazon.fr", "amazon.it", "amazon.es", "amazon.co.jp", "amazon.ca", "amazon.com.au", "amazon.in", "images-amazon.com", "ssl-images-amazon.com", "media-amazon.com"] },
    Service { id: "ebay", name: "eBay", category: "shopping", domains: &["ebay.com", "ebay.de", "ebay.co.uk", "ebayimg.com", "ebaystatic.com"] },
    Service { id: "aliexpress", name: "AliExpress", category: "shopping", domains: &["aliexpress.com", "alicdn.com"] },
    Service { id: "wish", name: "Wish", category: "shopping", domains: &["wish.com", "contextlogic.com"] },
    Service { id: "etsy", name: "Etsy", category: "shopping", domains: &["etsy.com", "etsystatic.com"] },
    Service { id: "shein", name: "SHEIN", category: "shopping", domains: &["shein.com", "shein.co.uk"] },
    Service { id: "temu", name: "Temu", category: "shopping", domains: &["temu.com"] },
    Service { id: "zalando", name: "Zalando", category: "shopping", domains: &["zalando.de", "zalando.at", "zalando.ch", "zalando.com", "ztat.net"] },
    Service { id: "otto", name: "OTTO", category: "shopping", domains: &["otto.de", "ottocdn.de"] },
    // ═══════════════════════ News ═══════════════════════
    Service { id: "bbc", name: "BBC", category: "news", domains: &["bbc.com", "bbc.co.uk", "bbci.co.uk"] },
    Service { id: "cnn", name: "CNN", category: "news", domains: &["cnn.com", "cnn.io"] },
    Service { id: "nytimes", name: "New York Times", category: "news", domains: &["nytimes.com", "nyt.com"] },
    Service { id: "guardian", name: "The Guardian", category: "news", domains: &["theguardian.com", "guim.co.uk"] },
    Service { id: "spiegel", name: "Der Spiegel", category: "news", domains: &["spiegel.de"] },
    Service { id: "bild", name: "BILD", category: "news", domains: &["bild.de"] },
    Service { id: "fox-news", name: "Fox News", category: "news", domains: &["foxnews.com", "foxbusiness.com"] },
    Service { id: "reuters", name: "Reuters", category: "news", domains: &["reuters.com"] },
    Service { id: "washingtonpost", name: "Washington Post", category: "news", domains: &["washingtonpost.com", "wpimg.net"] },
    Service { id: "buzzfeed", name: "BuzzFeed", category: "news", domains: &["buzzfeed.com", "buzzfeednews.com"] },
    Service { id: "vice", name: "VICE", category: "news", domains: &["vice.com"] },
    // ═══════════════════════ Gambling ═══════════════════════
    Service { id: "bet365", name: "bet365", category: "gambling", domains: &["bet365.com"] },
    Service { id: "betway", name: "Betway", category: "gambling", domains: &["betway.com"] },
    Service { id: "pokerstars", name: "PokerStars", category: "gambling", domains: &["pokerstars.com", "pokerstars.net"] },
    Service { id: "draftkings", name: "DraftKings", category: "gambling", domains: &["draftkings.com"] },
    Service { id: "fanduel", name: "FanDuel", category: "gambling", domains: &["fanduel.com"] },
    Service { id: "stake", name: "Stake", category: "gambling", domains: &["stake.com"] },
    Service { id: "888casino", name: "888casino", category: "gambling", domains: &["888casino.com", "888.com"] },
    Service { id: "bwin", name: "bwin", category: "gambling", domains: &["bwin.com"] },
    Service { id: "williamhill", name: "William Hill", category: "gambling", domains: &["williamhill.com"] },
    Service { id: "unibet", name: "Unibet", category: "gambling", domains: &["unibet.com"] },
    // ═══════════════════════ Dating ═══════════════════════
    Service { id: "tinder", name: "Tinder", category: "dating", domains: &["tinder.com", "gotinder.com"] },
    Service { id: "bumble", name: "Bumble", category: "dating", domains: &["bumble.com"] },
    Service { id: "okcupid", name: "OkCupid", category: "dating", domains: &["okcupid.com"] },
    Service { id: "hinge", name: "Hinge", category: "dating", domains: &["hinge.co"] },
    Service { id: "grindr", name: "Grindr", category: "dating", domains: &["grindr.com"] },
    Service { id: "parship", name: "Parship", category: "dating", domains: &["parship.de", "parship.com", "parship.at"] },
    Service { id: "elitepartner", name: "ElitePartner", category: "dating", domains: &["elitepartner.de", "elitepartner.at"] },
    // ═══════════════════════ VPN ═══════════════════════
    Service { id: "nordvpn", name: "NordVPN", category: "vpn", domains: &["nordvpn.com", "nordvpn.net"] },
    Service { id: "expressvpn", name: "ExpressVPN", category: "vpn", domains: &["expressvpn.com"] },
    Service { id: "surfshark", name: "Surfshark", category: "vpn", domains: &["surfshark.com"] },
    Service { id: "cyberghost", name: "CyberGhost", category: "vpn", domains: &["cyberghostvpn.com"] },
    Service { id: "protonvpn", name: "Proton VPN", category: "vpn", domains: &["protonvpn.com", "proton.me"] },
    Service { id: "mullvad", name: "Mullvad", category: "vpn", domains: &["mullvad.net"] },
    Service { id: "windscribe", name: "Windscribe", category: "vpn", domains: &["windscribe.com"] },
    Service { id: "ipvanish", name: "IPVanish", category: "vpn", domains: &["ipvanish.com"] },
    // ═══════════════════════ E-Mail ═══════════════════════
    Service { id: "gmail", name: "Gmail", category: "email", domains: &["mail.google.com", "gmail.com", "googlemail.com"] },
    Service { id: "outlook", name: "Outlook", category: "email", domains: &["outlook.live.com", "outlook.com"] },
    Service { id: "yahoo-mail", name: "Yahoo Mail", category: "email", domains: &["mail.yahoo.com"] },
    Service { id: "protonmail", name: "Proton Mail", category: "email", domains: &["protonmail.com", "proton.me"] },
    Service { id: "gmx", name: "GMX", category: "email", domains: &["gmx.net", "gmx.de", "gmx.at"] },
    Service { id: "web-de", name: "WEB.DE", category: "email", domains: &["web.de"] },
    Service { id: "tutanota", name: "Tuta", category: "email", domains: &["tutanota.com", "tuta.com"] },
    // ═══════════════════════ Productivity ═══════════════════════
    Service { id: "notion", name: "Notion", category: "productivity", domains: &["notion.so", "notion.com"] },
    Service { id: "trello", name: "Trello", category: "productivity", domains: &["trello.com"] },
    Service { id: "asana", name: "Asana", category: "productivity", domains: &["asana.com"] },
    Service { id: "jira", name: "Jira", category: "productivity", domains: &["atlassian.net", "atlassian.com", "jira.com"] },
    Service { id: "figma", name: "Figma", category: "productivity", domains: &["figma.com"] },
    Service { id: "canva", name: "Canva", category: "productivity", domains: &["canva.com"] },
    Service { id: "miro", name: "Miro", category: "productivity", domains: &["miro.com"] },
    Service { id: "airtable", name: "Airtable", category: "productivity", domains: &["airtable.com"] },
    Service { id: "clickup", name: "ClickUp", category: "productivity", domains: &["clickup.com"] },
    Service { id: "monday", name: "Monday.com", category: "productivity", domains: &["monday.com"] },
    Service { id: "linear", name: "Linear", category: "productivity", domains: &["linear.app"] },
    // ═══════════════════════ Education ═══════════════════════
    Service { id: "wikipedia", name: "Wikipedia", category: "education", domains: &["wikipedia.org", "wikimedia.org", "wikidata.org"] },
    Service { id: "chatgpt", name: "ChatGPT", category: "ki", domains: &["chat.openai.com", "openai.com", "chatgpt.com"] },
    Service { id: "quizlet", name: "Quizlet", category: "education", domains: &["quizlet.com"] },
    Service { id: "duolingo", name: "Duolingo", category: "education", domains: &["duolingo.com"] },
    Service { id: "coursera", name: "Coursera", category: "education", domains: &["coursera.org"] },
    Service { id: "udemy", name: "Udemy", category: "education", domains: &["udemy.com", "udemycdn.com"] },
    Service { id: "kahoot", name: "Kahoot!", category: "education", domains: &["kahoot.com", "kahoot.it"] },
    Service { id: "chegg", name: "Chegg", category: "education", domains: &["chegg.com"] },
    // ═══════════════════════ Crypto ═══════════════════════
    Service { id: "binance", name: "Binance", category: "crypto", domains: &["binance.com", "binance.us"] },
    Service { id: "coinbase", name: "Coinbase", category: "crypto", domains: &["coinbase.com"] },
    Service { id: "kraken", name: "Kraken", category: "crypto", domains: &["kraken.com"] },
    Service { id: "crypto-com", name: "Crypto.com", category: "crypto", domains: &["crypto.com"] },
    Service { id: "coingecko", name: "CoinGecko", category: "crypto", domains: &["coingecko.com"] },
    Service { id: "opensea", name: "OpenSea", category: "crypto", domains: &["opensea.io"] },
    Service { id: "metamask", name: "MetaMask", category: "crypto", domains: &["metamask.io"] },
    // ═══════════════════════ Adult ═══════════════════════
    Service { id: "pornhub", name: "Pornhub", category: "adult", domains: &["pornhub.com", "phncdn.com"] },
    Service { id: "xvideos", name: "xVideos", category: "adult", domains: &["xvideos.com"] },
    Service { id: "xhamster", name: "xHamster", category: "adult", domains: &["xhamster.com"] },
    Service { id: "onlyfans", name: "OnlyFans", category: "adult", domains: &["onlyfans.com"] },
    Service { id: "xnxx", name: "XNXX", category: "adult", domains: &["xnxx.com"] },
    Service { id: "stripchat", name: "Stripchat", category: "adult", domains: &["stripchat.com"] },
    Service { id: "chaturbate", name: "Chaturbate", category: "adult", domains: &["chaturbate.com"] },
    // ═══════════════════════ KI ═══════════════════════
    Service { id: "claude", name: "Claude", category: "ki", domains: &["claude.ai", "anthropic.com"] },
    Service { id: "gemini", name: "Google Gemini", category: "ki", domains: &["gemini.google.com", "bard.google.com", "aistudio.google.com"] },
    Service { id: "copilot", name: "Microsoft Copilot", category: "ki", domains: &["copilot.microsoft.com", "copilot.cloud.microsoft"] },
    Service { id: "perplexity", name: "Perplexity", category: "ki", domains: &["perplexity.ai"] },
    Service { id: "mistral", name: "Mistral", category: "ki", domains: &["chat.mistral.ai", "mistral.ai"] },
    Service { id: "huggingface", name: "Hugging Face", category: "ki", domains: &["huggingface.co"] },
    Service { id: "midjourney", name: "Midjourney", category: "ki", domains: &["midjourney.com"] },
    Service { id: "stability", name: "Stability AI", category: "ki", domains: &["stability.ai", "dreamstudio.ai"] },
    Service { id: "poe", name: "Poe", category: "ki", domains: &["poe.com"] },
    Service { id: "character", name: "Character.AI", category: "ki", domains: &["character.ai"] },
    Service { id: "deepseek", name: "DeepSeek", category: "ki", domains: &["deepseek.com", "chat.deepseek.com"] },
    Service { id: "you-com", name: "You.com", category: "ki", domains: &["you.com"] },
    Service { id: "jasper", name: "Jasper", category: "ki", domains: &["jasper.ai"] },
    Service { id: "writesonic", name: "Writesonic", category: "ki", domains: &["writesonic.com"] },
    Service { id: "runway", name: "Runway", category: "ki", domains: &["runwayml.com", "app.runwayml.com"] },
    Service { id: "elevenlabs", name: "ElevenLabs", category: "ki", domains: &["elevenlabs.io"] },
    Service { id: "suno", name: "Suno", category: "ki", domains: &["suno.com", "app.suno.ai"] },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_is_well_formed() {
        let mut ids = std::collections::HashSet::new();
        for service in services() {
            assert!(
                ids.insert(service.id),
                "duplicate service id {}",
                service.id
            );
            assert!(!service.name.is_empty());
            assert!(
                CATEGORIES.contains(&service.category),
                "{} has an unknown category {}",
                service.id,
                service.category
            );
            assert!(!service.domains.is_empty(), "{} has no domains", service.id);
            // Every listed domain must survive the rule parser, or it would be
            // silently dropped from the set.
            let set = service.domain_set();
            assert_eq!(
                set.len(),
                service.domains.len(),
                "{} has a domain the parser rejected",
                service.id
            );
        }
    }

    #[test]
    fn a_service_blocks_its_domains_and_their_subdomains() {
        let tiktok = service("tiktok").expect("tiktok in the catalogue");
        let set = tiktok.domain_set();
        assert!(set.blocks("tiktok.com"));
        assert!(set.blocks("www.tiktok.com"), "sub-domains too");
        assert!(!set.blocks("example.com"));
        assert_eq!(tiktok.object_id(), "svc:tiktok");
    }

    #[test]
    fn lookup_by_id() {
        assert!(service("youtube").is_some());
        assert!(service("svc:youtube").is_none(), "lookup takes the bare id");
        assert!(service("nope").is_none());
    }
}
