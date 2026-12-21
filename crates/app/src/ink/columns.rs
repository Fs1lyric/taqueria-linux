//! Zeron's fit policy (ZERON.md 4): columns open beside the page; when the window can't hold every
//! open column at its minimum plus the page's floor, the one opened longest ago closes first.
//! Widths are layout px.

#[derive(Clone, Copy, Debug)]
pub struct Col {
    pub min: f32,
    pub default: f32,
}

/// The detail column (activity now; posts, chat details later).
pub const DETAIL: Col = Col { min: 320., default: 380. };
/// shortcut: classic's screens hosted in the page clip below about 600 px; rebuilt screens use the
/// spec's 380 page floor instead, per screen, as each one lands.
pub const HOSTED_MIN: f32 = 600.;
/// Gap between cards.
pub const GAP: f32 = 4.;

/// `open`: each column's open stamp (bigger = opened more recently), `None` if closed.
/// Returns each column's width, `None` where it doesn't fit (or is closed).
pub fn fit(avail: f32, main_min: f32, cols: &[(Col, Option<u64>)]) -> Vec<Option<f32>> {
    let mut on: Vec<bool> = cols.iter().map(|(_, s)| s.is_some()).collect();
    let need = |on: &[bool]| cols.iter().zip(on).filter(|(_, o)| **o).map(|((c, _), _)| c.min + GAP).sum::<f32>() + main_min;
    while need(&on) > avail {
        let Some(oldest) = (0..cols.len()).filter(|&i| on[i]).min_by_key(|&i| cols[i].1) else { break };
        on[oldest] = false;
    }
    // Defaults where there's room; newest-opened keeps its default longest.
    let mut w: Vec<Option<f32>> = cols.iter().zip(&on).map(|((c, _), o)| o.then_some(c.default)).collect();
    let used = |w: &[Option<f32>]| w.iter().flatten().map(|x| x + GAP).sum::<f32>();
    let mut order: Vec<usize> = (0..cols.len()).filter(|&i| on[i]).collect();
    order.sort_by_key(|&i| cols[i].1);
    for &i in &order {
        let over = used(&w) + main_min - avail;
        if over <= 0. {
            break;
        }
        let c = cols[i].0;
        w[i] = w[i].map(|x| (x - over).max(c.min));
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oldest_closes_first_and_page_keeps_its_floor() {
        const LIST: Col = Col { min: 260., default: 340. };
        const MAIN_MIN: f32 = 380.;
        let cols = [(LIST, Some(1)), (DETAIL, Some(2))];
        // Wide: both at their defaults.
        assert_eq!(fit(1600., MAIN_MIN, &cols), vec![Some(340.), Some(380.)]);
        // Tight: the older list shrinks before anything closes.
        let w = fit(380. + 300. + 380. + 8., MAIN_MIN, &cols);
        assert_eq!(w, vec![Some(300.), Some(380.)]);
        // Too narrow for both: the list (opened first) goes.
        assert_eq!(fit(800., MAIN_MIN, &cols), vec![None, Some(380.)]);
        // Reopened list is newest now: the detail goes instead.
        assert_eq!(fit(800., MAIN_MIN, &[(LIST, Some(3)), (DETAIL, Some(2))]), vec![Some(340.), None]);
        // Nothing fits beside the page.
        assert_eq!(fit(600., MAIN_MIN, &cols), vec![None, None]);
    }
}
