"""Timers, with a manual clock (exact, instant) and, in a few tests, the real one."""
import time

import pytest

import brightkiln as bk


def manual():
    return bk.Scheduler(manual=True)


def test_after_calls_once_at_its_time_and_is_then_done():
    s, calls = manual(), []
    t = s.after(10, lambda: calls.append(s.now()))
    assert t.active and not t.repeating and t.interval == 10
    s.advance(9)
    assert s.update() == 0 and calls == []
    s.advance(1)
    assert s.update() == 1 and calls == [10]
    assert not t.active
    s.advance(100)
    assert s.update() == 0 and calls == [10]


def test_every_keeps_its_rhythm_and_can_be_cancelled():
    s, calls = manual(), []
    t = s.every(100, lambda: calls.append(s.now()))
    assert t.repeating
    for _ in range(40):
        s.advance(25)  # polls land exactly on the ticks
        s.update()
    assert calls == [100, 200, 300, 400, 500, 600, 700, 800, 900, 1000]
    assert t.cancel() is True and not t.active
    s.advance(1000)
    assert s.update() == 0 and len(calls) == 10
    assert t.cancel() is False, "cancelling twice says so"


def test_a_late_repeating_timer_fires_once_then_keeps_its_rhythm():
    s, calls = manual(), []
    s.every(100, lambda: calls.append(s.now()))
    s.advance(450)
    assert s.update() == 1 and len(calls) == 1, "four ticks were missed: one call, not a burst"
    assert s.next_due() == 50
    s.advance(50)
    assert s.update() == 1 and len(calls) == 2


def test_timers_due_together_run_in_the_order_they_were_made():
    s, calls = manual(), []
    s.after(10, lambda: calls.append("a"))
    s.after(5, lambda: calls.append("b"))
    s.after(10, lambda: calls.append("c"))
    s.advance(10)
    s.update()
    assert calls == ["b", "a", "c"]


def test_a_timer_made_inside_a_callback_waits_for_the_next_update():
    s, calls = manual(), []

    def first():
        calls.append(1)
        s.after(0, lambda: calls.append(2))

    s.after(0, first)
    assert s.update() == 1 and calls == [1], "the new timer must not run in the update that made it"
    assert s.update() == 1 and calls == [1, 2]


def test_a_callback_can_cancel_a_timer_that_is_due_in_the_same_update():
    s, calls = manual(), []
    victim = s.after(10, lambda: calls.append("victim"))
    s.after(5, lambda: (calls.append("canceller"), victim.cancel()))  # due earlier, so it runs first
    s.advance(10)
    assert s.update() == 1 and calls == ["canceller"], "the cancelled timer must not run"
    assert not victim.active


def test_a_repeating_timer_can_cancel_itself_from_its_own_callback():
    s, calls = manual(), []
    t = s.every(10, lambda: (calls.append(1), len(calls) == 3 and t.cancel()))
    for _ in range(10):
        s.advance(10)
        s.update()
    assert len(calls) == 3 and not t.active


def test_every_due_callback_runs_even_if_one_raises_and_the_first_error_is_raised():
    s, calls = manual(), []

    def boom():
        raise ValueError("first")

    s.after(1, boom)
    s.after(1, lambda: calls.append("second"))
    s.after(1, lambda: (_ for _ in ()).throw(KeyError("third")))
    s.advance(1)
    with pytest.raises(ValueError, match="first"):
        s.update()
    assert calls == ["second"]


def test_more_than_one_batch_of_timers_due_at_once():
    s, calls = manual(), []
    for i in range(150):
        s.after(0, lambda i=i: calls.append(i))
    assert s.update() == 150
    assert calls == list(range(150))


def test_without_a_callback_a_timer_posts_a_timer_event():
    s = manual()
    t = s.after(5)
    s.advance(5)
    assert s.update() == 1
    events = s.take_events()
    assert [(e.type, e.timer) for e in events] == [(bk.TIMER, t)]
    assert s.take_events() == []


def test_a_repeating_timer_that_is_not_listened_to_queues_at_most_one_event():
    s = manual()
    t = s.every(10)
    for _ in range(5):
        s.advance(10)
        s.update()
    assert len(s.take_events()) == 1
    s.advance(10)
    s.update()
    assert [e.timer for e in s.take_events()] == [t]


def test_cancelling_removes_the_timers_waiting_event():
    s = manual()
    t = s.after(5)
    s.advance(5)
    s.update()
    t.cancel()
    assert s.take_events() == []


def test_the_scheduler_reports_its_state():
    s = manual()
    assert len(s) == 0 and s.next_due() is None and s.now() == 0
    a, b = s.after(30), s.every(10)
    assert len(s) == 2 and s.next_due() == 10
    s.advance(4)
    assert s.next_due() == 6 and s.now() == 4
    s.cancel_all()
    assert len(s) == 0 and s.next_due() is None and not a.active and not b.active


@pytest.mark.parametrize("bad", [-1, -0.001, float("nan"), float("inf"), float("-inf")])
def test_bad_delays_are_value_errors(bad):
    with pytest.raises(ValueError):
        manual().after(bad)


@pytest.mark.parametrize("bad", [True, "10", None, [1]])
def test_delays_must_be_numbers(bad):
    with pytest.raises(TypeError):
        manual().after(bad)


def test_every_needs_at_least_one_millisecond_and_after_accepts_zero_and_fractions():
    s = manual()
    with pytest.raises(ValueError):
        s.every(0)
    with pytest.raises(ValueError):
        s.every(0.5)
    assert s.after(0).interval == 0 and s.after(2.9).interval == 2, "fractions are cut to whole milliseconds"
    assert s.after(10**30).interval == 2**64 - 1, "absurdly long delays are capped, not an error"


def test_a_callback_must_be_callable_or_none():
    with pytest.raises(TypeError):
        manual().after(10, "not a function")


def test_only_a_manual_scheduler_can_be_advanced():
    with pytest.raises(bk.BrightkilnError, match="manual"):
        bk.Scheduler().advance(5)
    with pytest.raises(ValueError):
        manual().advance(-5)


def test_the_real_clock_fires_a_short_timer_after_about_that_long():
    s, calls = bk.Scheduler(), []
    start = time.perf_counter()
    s.after(40, lambda: calls.append(time.perf_counter() - start))
    assert s.update() == 0, "not immediately"
    deadline = time.perf_counter() + 5
    while not calls and time.perf_counter() < deadline:
        s.update()
        time.sleep(0.005)
    assert calls and calls[0] >= 0.035, calls  # never early
    assert s.now() >= 35


def test_the_default_scheduler_exists_and_starts_empty():
    assert isinstance(bk.timer, bk.Scheduler)
    assert len(bk.timer) == 0
    assert bk.TIMER == 15
