//! Đồng hồ logic lai (HLC) dạng chuỗi so sánh được theo từ điển.
//!
//! Định dạng: `{wall_ms:013}-{counter:05}-{node8}`.

#[derive(Debug, Clone)]
pub struct Hlc {
    node: String,
    wall_ms: i64,
    counter: u32,
}

impl Hlc {
    pub fn new(node: &str) -> Hlc {
        Hlc {
            node: node8(node),
            wall_ms: 0,
            counter: 0,
        }
    }

    /// Đổi nút ghi (ví dụ khi actor khác thiết bị); giữ nguyên trạng thái đồng hồ.
    pub fn set_node(&mut self, node: &str) {
        self.node = node8(node);
    }

    /// Sinh phiên bản mới, luôn lớn hơn mọi phiên bản đã sinh hoặc đã quan sát,
    /// kể cả khi đồng hồ treo tường bị lùi.
    pub fn tick(&mut self, wall_ms: i64) -> String {
        if wall_ms > self.wall_ms {
            self.wall_ms = wall_ms;
            self.counter = 0;
        } else {
            self.counter += 1;
        }
        format!("{:013}-{:05}-{}", self.wall_ms, self.counter, self.node)
    }

    /// Ghi nhận phiên bản từ nơi khác để lần `tick` sau vượt qua nó.
    /// Chuỗi sai định dạng bị bỏ qua.
    pub fn observe(&mut self, remote: &str) {
        let mut parts = remote.splitn(3, '-');
        let (Some(w), Some(c)) = (parts.next(), parts.next()) else {
            return;
        };
        let (Ok(w), Ok(c)) = (w.parse::<i64>(), c.parse::<u32>()) else {
            return;
        };
        if (w, c) > (self.wall_ms, self.counter) {
            self.wall_ms = w;
            self.counter = c;
        }
    }
}

/// 8 ký tự cuối của id thiết bị (bỏ dấu gạch): phần đầu của UUID v7 là dấu thời gian nên
/// nhiều thiết bị tạo cùng lúc sẽ trùng, còn phần đuôi là ngẫu nhiên.
fn node8(node: &str) -> String {
    let hex: Vec<char> = node.chars().filter(|c| *c != '-').collect();
    hex[hex.len().saturating_sub(8)..].iter().collect()
}
