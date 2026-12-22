from careerbrew import models, paths


def test_local_model_reservation_matches_route():
    local_routes = [route for route in models.routes() if route.name == "local"]
    assert len(local_routes) == 1, "config/models.yaml must define one local route"
    (local_route,) = local_routes
    assert local_route.provider == "ollama" and local_route.model.strip()

    reservation = paths.REPO_ROOT / ".agents/local-models"
    assert reservation.is_file(), "Reserve the local model in .agents/local-models"
    tags = ["".join(line.partition("#")[0].split()) for line in reservation.read_text(encoding="utf-8").splitlines()]
    assert [tag for tag in tags if tag] == [local_route.model], ".agents/local-models must reserve exactly the model from the local route in config/models.yaml"
