use std::sync::Mutex;
use std::time::{Duration, Instant};

const PREFIXES: [&str; 4] = [
    "",
    "https://ghfast.top/",
    "https://gh.3w.pm/",
    "https://ghproxy.net/",
];
pub(crate) const RELEASES: &str = "https://github.com/spacering-net/codeg/releases/";

#[derive(Default)]
struct Health {
    best: Option<(usize, Instant)>,
    failed: [Option<Instant>; 4],
}

static HEALTH: std::sync::LazyLock<Mutex<Health>> = std::sync::LazyLock::new(Mutex::default);

pub(crate) struct Route {
    pub url: String,
    index: Option<usize>,
}

impl Route {
    pub fn record(&self, success: bool) {
        let Some(index) = self.index else { return };
        let mut health = HEALTH.lock().unwrap_or_else(|e| e.into_inner());
        if success {
            health.best = Some((index, Instant::now() + Duration::from_secs(300)));
            health.failed[index] = None;
        } else {
            health.failed[index] = Some(Instant::now() + Duration::from_secs(30));
        }
    }
}

pub(crate) fn routes(url: &str) -> Vec<Route> {
    // 只给固定公开仓库的发布文件加前缀，私有地址、签名参数与自定义存储不转发。
    if !url.starts_with(RELEASES) || url.contains(['?', '#', '\\']) || url.contains("/../") {
        return vec![Route {
            url: url.into(),
            index: None,
        }];
    }
    let health = HEALTH.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let mut order: Vec<_> = (0..PREFIXES.len())
        .filter(|&i| !health.failed[i].is_some_and(|until| until > now))
        .collect();
    if order.is_empty() {
        order.push(0);
    }
    if let Some((best, until)) = health.best {
        if now < until {
            order.sort_by_key(|&i| i != best);
        }
    }
    order
        .into_iter()
        .map(|i| Route {
            url: format!("{}{url}", PREFIXES[i]),
            index: Some(i),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_update_routes_do_not_forward_private_parameters() {
        let url = format!("{RELEASES}download/v1/app.exe");
        assert_eq!(routes(&format!("{url}?token=private")).len(), 1);
        assert_eq!(
            routes("https://github.com/example/other/releases/download/v1/app.exe").len(),
            1
        );
        let all = routes(&url);
        assert_eq!(all.len(), 4);
        all[0].record(false);
        all[2].record(true);
        let next = routes(&url);
        assert_eq!(next.len(), 3);
        assert_eq!(next[0].url, all[2].url);
        *HEALTH.lock().unwrap() = Health::default();
    }
}
