import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { setTimeout as delay } from "node:timers/promises";
import { pathToFileURL } from "node:url";

const ZERO_SHA = "0000000000000000000000000000000000000000";
const MAX_FIELD_LEN = 1024;
const MAX_RETRIES = 5;

function parseHexColor(hex, fallback = 0x7289da) {
  if (!hex) return fallback;
  const cleaned = hex.trim().replace(/^#/, "");
  const parsed = Number.parseInt(cleaned, 16);
  return Number.isFinite(parsed) ? parsed : fallback;
}

function truncate(text, maxLen) {
  if (!text) return "";
  if (text.length <= maxLen) return text;
  return `${text.slice(0, Math.max(0, maxLen - 3))}...`;
}

function runGit(args, cwd) {
  return execFileSync("git", args, {
    cwd,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
  });
}

export function resolveCommitShas(event, fallbackSha, cwd = process.cwd()) {
  if (event?.deleted) {
    return [];
  }

  const before = event?.before || "";
  const after = event?.after || fallbackSha || "";
  const eventCommits = Array.isArray(event?.commits)
    ? event.commits.map((c) => c?.id).filter(Boolean)
    : [];

  let shas = [];

  if (before && before !== ZERO_SHA && after) {
    try {
      const output = runGit(["rev-list", "--reverse", `${before}..${after}`], cwd).trim();
      if (output) {
        shas = output.split(/\r?\n/).filter(Boolean);
      }
    } catch {
      // Force-push or shallow history where `before` is unreachable: fall back to event payload.
    }
  }

  if (shas.length === 0 && eventCommits.length > 0) {
    shas = eventCommits;
  }

  if (shas.length === 0 && after && after !== ZERO_SHA) {
    shas = [after];
  }

  return [...new Set(shas)];
}

export function readCommitDetails(sha, cwd = process.cwd()) {
  const metaRaw = runGit(
    ["show", "--no-patch", "--format=%H%x1f%h%x1f%an%x1f%aI%x1f%B", sha],
    cwd,
  );
  const [fullSha, shortSha, authorName, timestamp, ...messageParts] = metaRaw.split("\x1f");
  const message = messageParts.join("\x1f").trim() || "(no commit message)";

  const statusMap = new Map();
  const statusRaw = runGit(
    ["diff-tree", "--no-commit-id", "--name-status", "-r", "--root", "-m", "--first-parent", sha],
    cwd,
  ).trim();
  if (statusRaw) {
    for (const line of statusRaw.split(/\r?\n/)) {
      const parts = line.split("\t");
      if (parts.length >= 2) {
        const status = parts[0][0];
        const filePath = parts.length >= 3 ? parts[2] : parts[1];
        statusMap.set(filePath, status);
      }
    }
  }

  let totalAdditions = 0;
  let totalDeletions = 0;
  const files = [];
  const numstatRaw = runGit(
    ["diff-tree", "--no-commit-id", "--numstat", "-r", "--root", "-m", "--first-parent", sha],
    cwd,
  ).trim();
  if (numstatRaw) {
    for (const line of numstatRaw.split(/\r?\n/)) {
      const parts = line.split("\t");
      if (parts.length < 3) continue;
      const [addStr, delStr, ...pathParts] = parts;
      const filePath = pathParts.join("\t");
      const additions = addStr === "-" ? null : Number.parseInt(addStr, 10) || 0;
      const deletions = delStr === "-" ? null : Number.parseInt(delStr, 10) || 0;
      if (additions !== null) totalAdditions += additions;
      if (deletions !== null) totalDeletions += deletions;
      files.push({
        status: statusMap.get(filePath) || "M",
        path: filePath,
        additions,
        deletions,
      });
    }
  }

  return {
    sha: fullSha.trim(),
    shortSha: shortSha.trim(),
    authorName: authorName.trim(),
    timestamp: timestamp.trim(),
    message,
    files,
    totalAdditions,
    totalDeletions,
  };
}

function formatChangedFiles(files) {
  if (files.length === 0) {
    return "_No file changes_";
  }

  const lines = [];
  let length = 0;
  const reserveForOverflow = 40;

  for (let i = 0; i < files.length; i += 1) {
    const f = files[i];
    const diffLabel =
      f.additions === null || f.deletions === null
        ? "binary"
        : `+${f.additions} / -${f.deletions}`;
    const line = `\`[${f.status}]\` \`${f.path}\` (${diffLabel})`;
    const nextLength = length + line.length + (lines.length > 0 ? 1 : 0);

    if (nextLength > MAX_FIELD_LEN - reserveForOverflow) {
      const remaining = files.length - i;
      lines.push(`_... and ${remaining} more file${remaining === 1 ? "" : "s"}_`);
      break;
    }

    lines.push(line);
    length = nextLength;
  }

  return lines.join("\n");
}

export function buildCommitEmbed(commit, config) {
  const defaultColor = parseHexColor(config.embedColour, 0x7289da);
  let color = defaultColor;
  if (config.colourChanges) {
    if (commit.totalAdditions > commit.totalDeletions) {
      color = 0x43b581;
    } else if (commit.totalDeletions > commit.totalAdditions) {
      color = 0xf04747;
    }
  }

  const commitUrl = `${config.serverUrl}/${config.repository}/commit/${commit.sha}`;

  const fields = [
    {
      name: "Branch",
      value: `\`${truncate(config.branch || "unknown", 200)}\``,
      inline: true,
    },
    {
      name: "Author",
      value: truncate(commit.authorName || "Unknown", 200),
      inline: true,
    },
    {
      name: "Commit",
      value: `[\`${commit.shortSha}\`](${commitUrl})`,
      inline: true,
    },
    {
      name: "Commit Message",
      value: truncate(commit.message, MAX_FIELD_LEN),
      inline: false,
    },
    {
      name: `Changed Files (${commit.files.length})`,
      value: formatChangedFiles(commit.files),
      inline: false,
    },
  ];

  const embed = {
    title: config.embedTitle,
    description: config.embedDescription,
    url: commitUrl,
    color,
    fields,
    timestamp: commit.timestamp,
  };

  if (config.embedAuthorName) {
    embed.author = {
      name: config.embedAuthorName,
      ...(config.embedAuthorIconUrl ? { icon_url: config.embedAuthorIconUrl } : {}),
    };
  }
  if (config.embedThumbnailUrl) {
    embed.thumbnail = { url: config.embedThumbnailUrl };
  }
  if (config.embedImageUrl) {
    embed.image = { url: config.embedImageUrl };
  }
  if (config.embedFooterText) {
    embed.footer = {
      text: config.embedFooterText,
      ...(config.embedFooterIconUrl ? { icon_url: config.embedFooterIconUrl } : {}),
    };
  }

  return embed;
}

function summarizeErrorBody(text) {
  const compact = (text || "").replace(/\s+/g, " ").trim();
  return truncate(compact, 300);
}

export async function postEmbedToDiscord(webhookUrl, embed, fetchImpl = fetch, options = {}) {
  const url = new URL(webhookUrl);
  url.searchParams.set("wait", "true");
  const maxRetries = options.maxRetries ?? MAX_RETRIES;
  const baseBackoffMs = options.baseBackoffMs ?? 2000;
  const timeoutMs = options.timeoutMs ?? 15000;
  let lastError = null;

  for (let attempt = 1; attempt <= maxRetries; attempt += 1) {
    let response;
    try {
      response = await fetchImpl(url.toString(), {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "User-Agent": "OpenDigimonMastersOnline-Webhook/1.0",
        },
        body: JSON.stringify({ embeds: [embed] }),
        signal: AbortSignal.timeout(timeoutMs),
      });
    } catch (err) {
      lastError = err;
      if (attempt === maxRetries) {
        throw new Error(`Discord webhook network error after ${maxRetries} attempts: ${err.message}`);
      }
      const waitMs = baseBackoffMs * 2 ** (attempt - 1);
      console.warn(
        `Discord webhook network error (attempt ${attempt}/${maxRetries}): ${err.message}; retrying in ${waitMs}ms.`,
      );
      await delay(waitMs);
      continue;
    }

    if (response.status === 429) {
      let retrySeconds = Number.parseFloat(response.headers.get("retry-after") || "1");
      try {
        const body = await response.json();
        if (typeof body?.retry_after === "number" && body.retry_after > 0) {
          retrySeconds = body.retry_after;
        }
      } catch {
        // Keep header fallback when body is not JSON.
      }
      if (attempt === maxRetries) {
        throw new Error(`Discord webhook exceeded ${maxRetries} rate-limit retries.`);
      }
      const waitMs = Math.ceil(retrySeconds * 1000) + 100;
      console.warn(`Discord rate limit hit (attempt ${attempt}/${maxRetries}); waiting ${waitMs}ms.`);
      await delay(waitMs);
      continue;
    }

    if (response.status >= 500) {
      const errorText = summarizeErrorBody(await response.text());
      lastError = new Error(`Discord webhook failed (${response.status}): ${errorText}`);
      if (attempt === maxRetries) {
        throw lastError;
      }
      const waitMs = baseBackoffMs * 2 ** (attempt - 1);
      console.warn(
        `Discord transient ${response.status} error (attempt ${attempt}/${maxRetries}); retrying in ${waitMs}ms.`,
      );
      await delay(waitMs);
      continue;
    }

    if (!response.ok) {
      const errorText = summarizeErrorBody(await response.text());
      throw new Error(`Discord webhook failed (${response.status}): ${errorText}`);
    }

    const remaining = response.headers.get("x-ratelimit-remaining");
    const resetAfter = Number.parseFloat(response.headers.get("x-ratelimit-reset-after") || "0");
    if (remaining === "0" && Number.isFinite(resetAfter) && resetAfter > 0) {
      await delay(Math.ceil(resetAfter * 1000) + 100);
    }

    return;
  }

  throw lastError || new Error(`Discord webhook failed after ${maxRetries} attempts.`);
}

async function main() {
  const webhookUrl = process.env.DISCORD_WEBHOOK_URL;
  if (!webhookUrl) {
    throw new Error("DISCORD_WEBHOOK_URL environment variable is required.");
  }

  const eventPath = process.env.GITHUB_EVENT_PATH;
  const event = eventPath ? JSON.parse(readFileSync(eventPath, "utf8")) : {};
  const shas = resolveCommitShas(event, process.env.GITHUB_SHA);

  if (shas.length === 0) {
    console.log("No commits to notify (branch deletion or empty push).");
    return;
  }

  const config = {
    serverUrl: (process.env.GITHUB_SERVER_URL || "https://github.com").replace(/\/$/, ""),
    repository: process.env.GITHUB_REPOSITORY || "",
    branch: process.env.GITHUB_REF_NAME || "",
    embedTitle: process.env.EMBED_TITLE || "New Commit",
    embedDescription:
      process.env.EMBED_DESCRIPTION || "A new commit was pushed to Open Digimon Masters Online.",
    embedColour: process.env.EMBED_COLOUR || "#7289DA",
    colourChanges: process.env.COLOUR_CHANGES !== "false",
    embedAuthorName: process.env.EMBED_AUTHOR_NAME || "",
    embedAuthorIconUrl: process.env.EMBED_AUTHOR_ICON_URL || "",
    embedThumbnailUrl: process.env.EMBED_THUMBNAIL_URL || "",
    embedImageUrl: process.env.EMBED_IMAGE_URL || "",
    embedFooterText: process.env.EMBED_FOOTER_TEXT || "",
    embedFooterIconUrl: process.env.EMBED_FOOTER_ICON_URL || "",
  };

  console.log(`Sending Discord notifications for ${shas.length} commit(s)...`);

  for (const sha of shas) {
    const commit = readCommitDetails(sha);
    const embed = buildCommitEmbed(commit, config);
    await postEmbedToDiscord(webhookUrl, embed);
    console.log(`Sent commit ${commit.shortSha}: ${commit.message.split(/\r?\n/)[0]}`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((err) => {
    console.error(err);
    process.exit(1);
  });
}
