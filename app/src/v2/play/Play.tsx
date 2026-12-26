import type { AppView } from '../Stage'
import type { ReactNode } from 'react'
export function Play({view,end,black,warning,trouble,shortcut}:{view:AppView,end:ReactNode,black:ReactNode,warning:string|null,trouble:ReactNode,shortcut:string}){
  const p=view.play
  return <main className="stage stageCenter">
    <header>huebeat {end}</header><section>{warning!=='消灯中'&&trouble}<h1>{view.blackout?'消灯中':p?.flow??'前回の用意で始めます'}</h1>
    {view.setup.low&&<p>おだやか出力　入</p>}<p>{shortcut}</p></section>{black}</main>
}
