-- How many questions a customer asked the assistant on a day. Counting stored messages gave the
-- questions back when a conversation was deleted.
CREATE TABLE assistant.questions (
    user_id uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    day     date NOT NULL,
    asked   integer NOT NULL,
    PRIMARY KEY (user_id, day)
);
