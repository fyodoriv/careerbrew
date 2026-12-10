import pytest

from careerbrew.work import projects, sessions


def test_archived_project_refuses_session_until_reactivated(home):
    projects.add("sample")
    projects.archive("sample")
    with pytest.raises(sessions.SessionError, match="work project activate sample"):
        sessions.open_session("sample", "sample-session")
    projects.archive("sample", on=False)
    assert sessions.open_session("sample", "sample-session")["id"] == "sample-session"
