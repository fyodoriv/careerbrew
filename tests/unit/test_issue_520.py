import pytest

from careerbrew.work import projects, sessions


@pytest.mark.parametrize("already_open", [False, True])
def test_archived_project_refuses_session_until_reactivated(home, already_open):
    projects.add("sample")
    if already_open:
        sessions.open_session("sample", "sample-session")
    before = sessions.listing()
    projects.archive("sample")
    with pytest.raises(sessions.SessionError, match="work project unarchive"):
        sessions.open_session("sample", "sample-session")
    assert sessions.listing() == before
    projects.archive("sample", on=False)
    resumed = sessions.open_session("sample", "sample-session")
    assert resumed["id"] == "sample-session"
    assert resumed["reused"] is already_open
