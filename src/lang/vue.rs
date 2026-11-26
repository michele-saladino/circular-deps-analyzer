//! Vue single-file components (`.vue`).
//!
//! Imports and exports come from the `<script>` and `<script setup>` blocks, which are
//! handled by the JavaScript/TypeScript functions. `src="..."` on `<script>`, `<style>`
//! and `<template>` counts as an import. A component always has a default export, even
//! with only `<script setup>`.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::{Project, js, unique};

static HTML_COMMENT: LazyLock<Regex> = re!(r"(?s)<!--.*?-->");
static SCRIPT: LazyLock<Regex> = re!(r"(?is)<script\b[^>]*>(.*?)</script\s*>");
static SRC_ATTR: LazyLock<Regex> =
    re!(r#"(?is)<(?:script|style|template)\b[^>]*?\ssrc\s*=\s*["']([^"']+)["']"#);

/// Removes `<!-- -->` comments, then the JS/TS comments inside each `<script>` block.
pub fn strip_comments(source: &str) -> String {
    let without_html_comments = HTML_COMMENT.replace_all(source, "");
    SCRIPT
        .replace_all(&without_html_comments, |caps: &regex::Captures| {
            let block = &caps[0];
            let body = &caps[1];
            block.replacen(body, &js::strip_comments(body), 1)
        })
        .into_owned()
}

pub fn find_imports(code: &str) -> Vec<String> {
    let script_imports = SCRIPT.captures_iter(code).flat_map(|caps| js::find_imports(&caps[1]));
    let src_attrs = SRC_ATTR.captures_iter(code).map(|caps| caps[1].to_string());
    unique(script_imports.chain(src_attrs))
}

pub fn find_exports(code: &str) -> Vec<String> {
    let script_exports = SCRIPT.captures_iter(code).flat_map(|caps| js::find_exports(&caps[1]));
    unique(script_exports.chain(["default".to_string()]))
}

/// Same rules as JavaScript/TypeScript.
pub fn resolve(import: &str, from: &Path, project: &Project) -> Option<PathBuf> {
    js::resolve(import, from, project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_imports_and_exports_in_script_blocks() {
        let src = r#"
<template>
  <MyButton @click="go" />
</template>

<script lang="ts">
export const meta = { name: 'Page' };
</script>

<script setup lang="ts">
import { ref } from 'vue';
import MyButton from './MyButton.vue';
import type { User } from '@/types';
// import Commented from './Commented.vue';
const count = ref(0);
</script>

<!-- <script>import Nope from './Nope.vue'</script> -->
<style scoped src="./page.css"></style>
"#;
        let code = strip_comments(src);
        assert_eq!(find_imports(&code), ["vue", "./MyButton.vue", "@/types", "./page.css"]);
        assert_eq!(find_exports(&code), ["meta", "default"]);
    }

    #[test]
    fn options_api_default_export() {
        let src = "<script>\nimport A from './A.vue'\nexport default { components: { A } }\n</script>";
        let code = strip_comments(src);
        assert_eq!(find_imports(&code), ["./A.vue"]);
        assert_eq!(find_exports(&code), ["default"]);
    }
}
