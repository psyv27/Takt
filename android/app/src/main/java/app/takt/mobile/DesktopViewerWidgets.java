package app.takt.mobile;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.drawable.Drawable;
import android.text.InputFilter;
import android.text.InputType;
import android.view.ActionMode;
import android.view.Menu;
import android.view.MenuItem;
import android.view.inputmethod.EditorInfo;
import android.widget.EditText;
import android.widget.ImageView;

/** Local-only viewer controls. No global key listener, clipboard access or input injection. */
final class DesktopViewerWidgets {
    static final class Preview extends ImageView {
        private int x=-1,y=-1;
        private final Paint marker=new Paint(Paint.ANTI_ALIAS_FLAG);
        Preview(Context c){super(c);}
        void marker(int x,int y){if(this.x==x&&this.y==y)return;this.x=x;this.y=y;invalidate();}
        @Override protected void onDraw(Canvas canvas){
            super.onDraw(canvas);Drawable d=getDrawable();
            if(d==null||x<0||y<0||d.getIntrinsicWidth()<=0||d.getIntrinsicHeight()<=0)return;
            float scale=Math.min((float)getWidth()/d.getIntrinsicWidth(),(float)getHeight()/d.getIntrinsicHeight());
            float w=d.getIntrinsicWidth()*scale,h=d.getIntrinsicHeight()*scale;
            float cx=(getWidth()-w)/2+w*x/65535f,cy=(getHeight()-h)/2+h*y/65535f;
            float r=10*getResources().getDisplayMetrics().density;
            marker.setStyle(Paint.Style.STROKE);marker.setStrokeWidth(3);marker.setColor(0xffffffff);
            canvas.drawCircle(cx,cy,r,marker);marker.setStrokeWidth(2);marker.setColor(0xff7d76fa);
            canvas.drawLine(cx-r*1.4f,cy,cx+r*1.4f,cy,marker);canvas.drawLine(cx,cy-r*1.4f,cx,cy+r*1.4f,marker);
        }
    }
    static final class CharacterField extends EditText {
        CharacterField(Context c){
            super(c);setSingleLine(true);setSaveEnabled(false);
            setInputType(InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
            setImeOptions(EditorInfo.IME_ACTION_SEND|EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING);
            setImportantForAutofill(IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
            setLongClickable(false);
            ActionMode.Callback noSelection=new ActionMode.Callback(){
                public boolean onCreateActionMode(ActionMode mode,Menu menu){return false;}
                public boolean onPrepareActionMode(ActionMode mode,Menu menu){return false;}
                public boolean onActionItemClicked(ActionMode mode,MenuItem item){return false;}
                public void onDestroyActionMode(ActionMode mode){}
            };
            setCustomSelectionActionModeCallback(noSelection);setCustomInsertionActionModeCallback(noSelection);
            setFilters(new InputFilter[]{(source,start,end,dest,dstart,dend)->{
                String candidate=dest.subSequence(0,dstart).toString()+source.subSequence(start,end)+dest.subSequence(dend,dest.length());
                return candidate.isEmpty()||DesktopControl.scalar(candidate)?null:dest.subSequence(dstart,dend);
            }});
        }
        @Override public boolean onTextContextMenuItem(int id){return false;}
    }
    private DesktopViewerWidgets(){}
}
