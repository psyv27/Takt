package app.takt.mobile;

/** Main-thread navigation, independent of text request generations and media's lifecycle. */
final class VoiceNavigation {
    static final class Call {
        final long community, channel;
        final String name;
        // The HTTPS worker may observe cancellation without touching UI state.
        volatile boolean cancelled;
        Call(long community,long channel,String name) {
            this.community=community;this.channel=channel;this.name=name;
        }
    }
    private long community, shownVoice;
    private String shownName="";
    private Call active;

    /** A text/catalog screen in the call's community does not change the call. */
    boolean navigate(long community,long voiceChannel,String name) {
        this.community=community;shownVoice=voiceChannel;shownName=name;
        if(active!=null && (active.community!=community || (voiceChannel!=0 && active.channel!=voiceChannel))) {
            stop();return true;
        }
        return false;
    }
    Call begin(){
        if(community<=0 || shownVoice<=0 || active!=null) return null;
        return active=new Call(community,shownVoice,shownName);
    }
    Call active(){return active;}
    boolean isCurrent(Call call){return active!=null && active==call && !call.cancelled;}
    boolean showingVoice(){return shownVoice!=0;}
    boolean showingCall(){return active!=null && active.community==community && active.channel==shownVoice;}
    Call stop(){
        Call old=active;active=null;
        if(old!=null)old.cancelled=true;
        return old;
    }
}
