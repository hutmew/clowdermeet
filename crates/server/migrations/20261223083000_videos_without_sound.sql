-- The sound of a video is added after the recording. If that fails, people get the video without it.
alter table recordings
    drop constraint recordings_video_check,
    add constraint recordings_video_check
        check (video in ('none', 'finishing', 'complete', 'without_sound', 'lost'));
