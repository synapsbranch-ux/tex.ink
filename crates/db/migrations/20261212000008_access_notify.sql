-- Announces access changes so open collaboration sockets can be downgraded
-- or closed at once. Payload: {"project_id": uuid|null, "user_id": uuid|null}.

CREATE FUNCTION texink_notify_member_change() RETURNS trigger AS $$
DECLARE
    row record;
BEGIN
    IF TG_OP = 'DELETE' THEN row := OLD; ELSE row := NEW; END IF;
    IF TG_OP = 'UPDATE' AND OLD.role = NEW.role THEN RETURN NULL; END IF;
    PERFORM pg_notify('texink_access',
        json_build_object('project_id', row.project_id, 'user_id', row.user_id)::text);
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER project_members_access
    AFTER INSERT OR UPDATE OR DELETE ON project_members
    FOR EACH ROW EXECUTE FUNCTION texink_notify_member_change();

CREATE FUNCTION texink_notify_ban_change() RETURNS trigger AS $$
BEGIN
    IF OLD.banned_at IS DISTINCT FROM NEW.banned_at THEN
        PERFORM pg_notify('texink_access',
            json_build_object('project_id', NULL, 'user_id', NEW.id)::text);
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER users_ban_access
    AFTER UPDATE OF banned_at ON users
    FOR EACH ROW EXECUTE FUNCTION texink_notify_ban_change();

CREATE FUNCTION texink_notify_project_delete() RETURNS trigger AS $$
BEGIN
    PERFORM pg_notify('texink_access',
        json_build_object('project_id', OLD.id, 'user_id', NULL)::text);
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER projects_delete_access
    AFTER DELETE ON projects
    FOR EACH ROW EXECUTE FUNCTION texink_notify_project_delete();
