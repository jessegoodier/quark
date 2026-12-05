-- Worker `artifact` messages the projector has handled, so each status line
-- is published to the Project's library once. `slug` is the artifact it
-- became; `error` says why it could not be published.

CREATE TABLE artifact_publications (
    task_event_id INTEGER PRIMARY KEY REFERENCES task_events(id) ON DELETE CASCADE,
    project_id    TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    slug          TEXT,
    error         TEXT,
    handled_at    TEXT NOT NULL
);
