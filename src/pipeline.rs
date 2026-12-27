use crate::common::{AppTarget, WheelEvent};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct ScrollBatch {
    previous: Option<AppTarget>,
    remainder: i32,
    last: Option<Instant>,
}

fn same_app(a:&AppTarget,b:&AppTarget)->bool {
    if !a.app_id.is_empty() && !b.app_id.is_empty() {
        a.app_id.eq_ignore_ascii_case(&b.app_id) && a.executable==b.executable
    } else {
        a.executable==b.executable && a.pids==b.pids
    }
}
impl ScrollBatch {
    pub fn process(
        &mut self,
        events: &[WheelEvent],
        mut resolve: impl FnMut(i32, i32) -> Option<AppTarget>,
        mut apply: impl FnMut(&AppTarget, i32),
    ) {
        let mut pending: Option<(AppTarget, i32)> = None;
        let mut prior_point = None;
        let mut target = None;
        let flush = |pending: &mut Option<(AppTarget, i32)>, apply: &mut dyn FnMut(&AppTarget, i32)| {
            if let Some((app, steps)) = pending.take() {
                if steps != 0 { apply(&app, steps); }
            }
        };
        for event in events {
            if prior_point != Some((event.x, event.y)) {
                target = resolve(event.x, event.y);
                prior_point = Some((event.x, event.y));
            }
            let Some(app) = &target else {
                flush(&mut pending, &mut apply);
                self.previous = None;
                self.remainder = 0;
                continue;
            };
            let now = Instant::now();
            if !self.previous.as_ref().is_some_and(|previous|same_app(previous,app)) ||
                self.last.is_none_or(|last| now.duration_since(last) > Duration::from_millis(600)) {
                self.remainder = 0;
            }
            self.previous = Some(app.clone());
            self.last = Some(now);
            self.remainder = self.remainder.saturating_add(event.delta);
            let steps = self.remainder / 120;
            self.remainder %= 120;
            if steps == 0 { continue; }
            if pending.as_ref().is_some_and(|(previous, count)| !same_app(previous,app) || count.signum() != steps.signum()) {
                flush(&mut pending, &mut apply);
            }
            if let Some((_, count)) = pending.as_mut() { *count = count.saturating_add(steps); }
            else { pending = Some((app.clone(), steps)); }
        }
        flush(&mut pending, &mut apply);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn target(x:i32, _:i32)->Option<AppTarget> {
        (x > 0).then(|| AppTarget {app_id:x.to_string(), display_name:x.to_string(), ..Default::default()})
    }
    fn event(x:i32,delta:i32)->WheelEvent {WheelEvent{x,y:0,delta,enqueued_at:Instant::now()}}
    #[test]
    fn fast_burst_single_lookup_without_loss() {
        let mut batch=ScrollBatch::default();
        let mut lookups=0;
        let mut result=vec![];
        batch.process(&vec![event(1,120);1000],|x,y|{lookups+=1;target(x,y)},|a,n|result.push((a.app_id.clone(),n)));
        assert_eq!(result,vec![("1".into(),1000)]);
        assert_eq!(lookups,1);
    }
    #[test]
    fn opposite_direction_and_app_boundaries() {
        let mut b=ScrollBatch::default(); let mut r=vec![];
        b.process(&[event(1,120), event(1,-120), event(2,240),event(0,120),event(2,-120)],target,|a,n|r.push((a.app_id.clone(),n)));
        assert_eq!(r,vec![("1".into(),1),("1".into(),-1),("2".into(),2),("2".into(),-1)]);
    }
    #[test]
    fn fractional_input_not_lost_or_transferred() {
        let mut b=ScrollBatch::default();let mut r=vec![];
        b.process(&[event(1,40),event(1,40)],target,|a,n|r.push((a.app_id.clone(),n)));
        b.process(&[event(1,40),event(1,80),event(2,40),event(2,80)],target,|a,n|r.push((a.app_id.clone(),n)));
        assert_eq!(r,vec![("1".into(),1),("2".into(),1)]);
    }
    #[test]
    fn changing_window_title_keeps_fractional_scroll() {
        let mut b=ScrollBatch::default();
        let mut result=vec![];
        b.process(&[event(1,80)],|_,_|Some(AppTarget{app_id:"Discord".into(),display_name:"first".into(),..Default::default()}),|a,n|result.push((a.app_id.clone(),n)));
        b.process(&[event(1,40)],|_,_|Some(AppTarget{app_id:"discord".into(),display_name:"changed".into(),..Default::default()}),|a,n|result.push((a.app_id.clone(),n)));
        assert_eq!(result,vec![("discord".into(),1)]);
    }
}
